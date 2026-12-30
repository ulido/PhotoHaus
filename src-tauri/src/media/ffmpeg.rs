use crate::error::{AppError, AppResult};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Resolves a media helper binary (`ffmpeg` or `ffprobe`):
/// 1. Bundled Tauri sidecar located next to the running executable (zero-setup on 2016 Intel Mac)
/// 2. Standard Homebrew / macOS locations
/// 3. System PATH fallback
pub fn find_binary(name: &str) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let direct = dir.join(name);
            if direct.exists() {
                return Some(direct);
            }
            #[cfg(target_os = "windows")]
            {
                let exe_win = dir.join(format!("{name}.exe"));
                if exe_win.exists() {
                    return Some(exe_win);
                }
            }
        }
    }

    let candidates = [
        format!("/opt/homebrew/bin/{name}"),
        format!("/usr/local/bin/{name}"),
        format!("/usr/bin/{name}"),
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
    }

    // Fallback: check if accessible on PATH
    if Command::new(name)
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return Some(PathBuf::from(name));
    }

    None
}

#[derive(Debug, Default, Clone)]
pub struct VideoProbe {
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub creation_time: Option<String>,
}

/// Parses QuickTime/MP4 creation timestamps into local wall-clock `YYYY-MM-DDTHH:MM:SS`.
pub fn normalize_video_creation_time(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 10 {
        return None;
    }
    // Reject bogus epoch/zero dates written by some older cameras
    if trimmed.starts_with("0000") || trimmed.starts_with("1904-01-01") {
        return None;
    }
    // Full RFC3339 / ISO-8601 with timezone (e.g. "2020-09-12T12:35:22.000000Z" or "+0200")
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        if trimmed.ends_with('Z') || trimmed.ends_with('z') {
            return Some(
                dt.with_timezone(&chrono::Local)
                    .format("%Y-%m-%dT%H:%M:%S")
                    .to_string(),
            );
        }
        // QuickTime creationdate already includes the camera's local offset (+0200) -> keep wall-clock time
        return Some(dt.format("%Y-%m-%dT%H:%M:%S").to_string());
    }
    // Apple QuickTime format with "+0200" (no colon in offset)
    if let Ok(dt) = chrono::DateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S%z") {
        return Some(dt.format("%Y-%m-%dT%H:%M:%S").to_string());
    }
    // Bare "YYYY-MM-DD HH:MM:SS" or "YYYY-MM-DDTHH:MM:SS"
    let date_part = trimmed[0..10].replace(':', "-");
    if !date_part[0..4].chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if trimmed.len() >= 19 {
        let time_part = &trimmed[11..19];
        return Some(format!("{date_part}T{time_part}"));
    }
    Some(date_part)
}

pub fn probe_video(path: &Path) -> VideoProbe {
    let Some(ffprobe) = find_binary("ffprobe") else {
        return VideoProbe::default();
    };
    let output = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height:stream_tags=creation_time:format=duration:format_tags=creation_time,com.apple.quicktime.creationdate",
            "-of",
            "json",
        ])
        .arg(path)
        .output();

    let Ok(out) = output else {
        return VideoProbe::default();
    };
    if !out.status.success() {
        return VideoProbe::default();
    }

    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return VideoProbe::default();
    };

    let width = val["streams"][0]["width"].as_i64();
    let height = val["streams"][0]["height"].as_i64();
    let duration_ms = val["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .map(|sec| (sec * 1000.0).round() as i64);

    // Prefer Apple QuickTime creationdate (preserves local camera timezone), then format/stream creation_time
    let creation_raw = val["format"]["tags"]["com.apple.quicktime.creationdate"]
        .as_str()
        .or_else(|| val["format"]["tags"]["creation_time"].as_str())
        .or_else(|| val["streams"][0]["tags"]["creation_time"].as_str());
    let creation_time = creation_raw.and_then(normalize_video_creation_time);

    VideoProbe {
        width,
        height,
        duration_ms,
        creation_time,
    }
}

/// Extracts a single JPEG frame from a video into `out_jpeg` (never modifies source video).
pub fn extract_video_poster(video_path: &Path, out_jpeg: &Path) -> AppResult<()> {
    let ffmpeg = find_binary("ffmpeg")
        .ok_or_else(|| AppError::Image("ffmpeg nicht gefunden (für Video-Vorschau benötigt)".into()))?;

    // Try seeking to 1.0s first; if the video is very short, retry at 0s
    let try_seek = |seek: &str| -> std::io::Result<std::process::Output> {
        Command::new(&ffmpeg)
            .args(["-y", "-ss", seek, "-i"])
            .arg(video_path)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale='min(480,iw)':-2",
                "-q:v",
                "4",
            ])
            .arg(out_jpeg)
            .output()
    };

    let first = try_seek("00:00:01")?;
    if first.status.success() && out_jpeg.exists() && std::fs::metadata(out_jpeg)?.len() > 0 {
        return Ok(());
    }
    let second = try_seek("00:00:00")?;
    if second.status.success() && out_jpeg.exists() && std::fs::metadata(out_jpeg)?.len() > 0 {
        return Ok(());
    }
    Err(AppError::Image(format!(
        "Video-Vorschau fehlgeschlagen: {}",
        String::from_utf8_lossy(&second.stderr)
    )))
}

/// Returns true for legacy video containers that Safari/WKWebView cannot play natively.
pub fn needs_web_transcode(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    matches!(ext.as_str(), "avi" | "mpg" | "mpeg" | "wmv" | "3gp" | "mts" | "m2ts")
}

/// Transcodes a legacy video (AVI/WMV/MPG/3GP/MTS) into a locally cached web-playable H.264/AAC MP4.
/// Strictly read-only on the original NAS file.
pub fn transcode_for_playback(src_video: &Path, cached_mp4: &Path) -> AppResult<()> {
    if cached_mp4.exists() && std::fs::metadata(cached_mp4)?.len() > 0 {
        return Ok(());
    }
    if let Some(parent) = cached_mp4.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let ffmpeg = find_binary("ffmpeg")
        .ok_or_else(|| AppError::Image("ffmpeg nicht gefunden (für AVI/WMV-Wiedergabe benötigt)".into()))?;

    let tmp_out = cached_mp4.with_extension("mp4.tmp");
    let _ = std::fs::remove_file(&tmp_out);

    let output = Command::new(ffmpeg)
        .args(["-y", "-i"])
        .arg(src_video)
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "23",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ])
        .arg(&tmp_out)
        .output()?;

    if !output.status.success() {
        let _ = std::fs::remove_file(&tmp_out);
        return Err(AppError::Image(format!(
            "Video-Konvertierung fehlgeschlagen: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }

    crate::db::replace_file(&tmp_out, cached_mp4)?;
    prune_lru_cache(cached_mp4.parent(), 2 * 1024 * 1024 * 1024); // 2 GB cap
    Ok(())
}

/// Converts a HEIC/HEIF image to a local JPEG file using macOS `sips` (native, fast on Intel & Apple Silicon)
/// with `ffmpeg` fallback on non-macOS systems. Strictly read-only on the source HEIC.
pub fn decode_heic_to_jpeg(heic_path: &Path, out_jpeg: &Path, max_dim: Option<u32>) -> AppResult<()> {
    if let Some(parent) = out_jpeg.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_out = out_jpeg.with_extension("jpg.tmp");
    let _ = std::fs::remove_file(&tmp_out);

    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("/usr/bin/sips");
        cmd.args(["-s", "format", "jpeg", "-s", "formatOptions", "90"]);
        if let Some(dim) = max_dim {
            cmd.args(["-Z", &dim.to_string()]);
        }
        cmd.arg(heic_path).arg("--out").arg(&tmp_out);
        if let Ok(out) = cmd.output() {
            if out.status.success() && tmp_out.exists() {
                crate::db::replace_file(&tmp_out, out_jpeg)?;
                return Ok(());
            }
        }
    }

    // Cross-platform fallback via ffmpeg
    if let Some(ffmpeg) = find_binary("ffmpeg") {
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-y", "-i"]).arg(heic_path);
        if let Some(dim) = max_dim {
            cmd.args(["-vf", &format!("scale='min({dim},iw)':-2")]);
        }
        cmd.args(["-q:v", "3", "-f", "image2"]).arg(&tmp_out);
        let out = cmd.output()?;
        if out.status.success() && tmp_out.exists() {
            crate::db::replace_file(&tmp_out, out_jpeg)?;
            return Ok(());
        }
    }

    Err(AppError::Image(format!(
        "HEIC-Datei konnte nicht gelesen werden: {}",
        heic_path.display()
    )))
}

pub fn prune_lru_cache(dir: Option<&Path>, max_bytes: u64) {
    let Some(dir) = dir else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total: u64 = 0;

    for e in entries.flatten() {
        if let Ok(meta) = e.metadata() {
            if meta.is_file() {
                let len = meta.len();
                let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                total = total.saturating_add(len);
                files.push((e.path(), len, mtime));
            }
        }
    }

    if total <= max_bytes {
        return;
    }

    files.sort_by_key(|(_, _, m)| *m);
    for (p, len, _) in files {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(p).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}
