use crate::db::media::MediaItemDto;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::media::ffmpeg::decode_heic_to_jpeg;
use crate::media::scanner::{is_heic, read_exif_metadata};
use crate::media::thumbnails::{apply_exif_orientation, apply_user_rotation};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use quick_xml::events::Event;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovableDrive {
    pub name: String,
    pub path: String,
    pub available_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportEstimate {
    pub album_name: String,
    pub photo_count: usize,
    pub video_count: usize,
    pub estimated_bytes: u64,
    pub available_bytes: Option<u64>,
    pub has_enough_space: bool,
    pub missing_files: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportOptions {
    pub album_id: i64,
    pub destination_dir: String,
    pub prefix_order_numbers: bool, // default true -> 001_IMG_4324.jpg
    pub quality: String,            // "original" | "full_hd"
    pub include_videos: bool,       // default true
    pub create_subfolder: bool,     // default true -> <dest>/<album_name>/
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgressEvent {
    pub current: usize,
    pub total: usize,
    pub current_filename: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    pub output_dir: String,
    pub exported_count: usize,
    pub skipped_missing: usize,
    pub total_bytes_written: u64,
}

#[derive(Debug, Default, Clone)]
pub struct DiskUtilInfo {
    pub internal: Option<bool>,
    pub writable: Option<bool>,
    pub ejectable: Option<bool>,
    pub bus_protocol: Option<String>,
    pub virtual_or_physical: Option<String>,
    pub volume_name: Option<String>,
    pub filesystem_type: Option<String>,
}

/// Parses the flat top-level `<dict>` returned by `diskutil info -plist <volume>`.
pub fn parse_diskutil_plist(xml: &str) -> DiskUtilInfo {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut pairs: HashMap<String, String> = HashMap::new();
    let mut depth = 0usize;
    let mut current_key: Option<String> = None;
    let mut reading_key = false;
    let mut reading_str = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_lowercase();
                if tag == "dict" {
                    depth += 1;
                } else if depth == 1 {
                    match tag.as_str() {
                        "key" => reading_key = true,
                        "string" | "integer" => reading_str = true,
                        _ => {}
                    }
                }
            }
            Ok(Event::Empty(ref e)) => {
                if depth == 1 {
                    let tag = String::from_utf8_lossy(e.name().as_ref()).to_lowercase();
                    if let Some(k) = current_key.take() {
                        match tag.as_str() {
                            "true" => {
                                pairs.insert(k, "true".into());
                            }
                            "false" => {
                                pairs.insert(k, "false".into());
                            }
                            _ => {}
                        }
                    }
                }
            }
            Ok(Event::Text(ref e)) => {
                if depth == 1 {
                    let text = e.unescape().map(|c| c.to_string()).unwrap_or_default();
                    if reading_key {
                        current_key = Some(text);
                    } else if reading_str {
                        if let Some(k) = current_key.take() {
                            pairs.insert(k, text);
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_lowercase();
                match tag.as_str() {
                    "dict" => depth = depth.saturating_sub(1),
                    "key" => reading_key = false,
                    "string" | "integer" => reading_str = false,
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    DiskUtilInfo {
        internal: pairs.get("Internal").map(|v| v == "true"),
        writable: pairs
            .get("WritableVolume")
            .or_else(|| pairs.get("Writable"))
            .map(|v| v == "true"),
        ejectable: pairs
            .get("Ejectable")
            .or_else(|| pairs.get("RemovableMediaOrExternalDevice"))
            .map(|v| v == "true"),
        bus_protocol: pairs.get("BusProtocol").cloned(),
        virtual_or_physical: pairs.get("VirtualOrPhysical").cloned(),
        volume_name: pairs.get("VolumeName").cloned(),
        filesystem_type: pairs.get("FilesystemType").cloned(),
    }
}

/// Heuristic filtering strictly to external writable USB drives / USB sticks / SD cards:
/// - Excludes internal disks, SMB/AFP/NFS network shares, mounted .dmg disk images,
///   read-only volumes, Time Machine / backup volumes, and PhotoHaus's own library/backup paths.
pub fn is_usb_export_candidate(
    info: &DiskUtilInfo,
    mount_path: &Path,
    excluded_paths: &[PathBuf],
) -> bool {
    // 1. Never suggest PhotoHaus's own library roots or backup target
    for excl in excluded_paths {
        if mount_path == excl || excl.starts_with(mount_path) || mount_path.starts_with(excl) {
            return false;
        }
    }

    // 2. Must be external (never internal SSD/partitions)
    if info.internal != Some(false) {
        return false;
    }

    // 3. Must be writable (skips read-only DMGs and read-only APFS Time Machine volumes)
    if info.writable == Some(false) {
        return false;
    }

    // 4. Reject virtual disk images (.dmg)
    if let Some(vp) = &info.virtual_or_physical {
        if vp.eq_ignore_ascii_case("virtual") {
            return false;
        }
    }

    // 5. Require external USB or SD card bus protocol (excludes Disk Image, SATA, PCI, SMB)
    let proto = info
        .bus_protocol
        .as_deref()
        .unwrap_or("")
        .to_lowercase();
    let is_usb_or_sd = proto.contains("usb")
        || proto.contains("secure digital")
        || proto == "sd"
        || proto.contains("card reader");
    if !is_usb_or_sd {
        return false;
    }

    // 6. Exclude Time Machine / backup drives by marker files or volume name
    let name_lower = info
        .volume_name
        .as_deref()
        .or_else(|| mount_path.file_name().and_then(|s| s.to_str()))
        .unwrap_or("")
        .to_lowercase();
    if name_lower.contains("time machine")
        || name_lower.contains("timemachine")
        || name_lower.contains("backups of")
        || name_lower.contains("backup")
        || name_lower.contains("sicherung")
    {
        return false;
    }

    let tm_markers = [
        "Backups.backupdb",
        "backup_manifest.plist",
        ".com.apple.timemachine.donotpresent",
        "tmbootpicker.efi",
    ];
    for marker in tm_markers {
        if mount_path.join(marker).exists() {
            return false;
        }
    }

    // Check for *.backupbundle at root (macOS Time Machine bundle)
    if let Ok(rd) = std::fs::read_dir(mount_path) {
        for entry in rd.flatten().take(40) {
            let fname = entry.file_name().to_string_lossy().to_lowercase();
            if fname.ends_with(".backupbundle") {
                return false;
            }
        }
    }

    true
}

pub fn is_backup_volume_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("time machine")
        || lower.contains("timemachine")
        || lower.contains("backups of")
        || lower.contains("backup")
        || lower.contains("sicherung")
}

/// Parses PowerShell `ConvertTo-Json` output describing Windows removable/USB volumes.
/// Handles both a single JSON object (when 1 drive is connected) and an array of objects.
pub fn parse_windows_usb_volumes_json(
    json_str: &str,
    excluded_paths: &[PathBuf],
) -> Vec<RemovableDrive> {
    let trimmed = json_str.trim();
    if trimmed.is_empty() {
        return vec![];
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return vec![];
    };
    let rows: Vec<&serde_json::Value> = match &val {
        serde_json::Value::Array(arr) => arr.iter().collect(),
        serde_json::Value::Object(_) => vec![&val],
        _ => return vec![],
    };

    let mut out = Vec::new();
    for row in rows {
        let Some(letter_raw) = row.get("DriveLetter").and_then(|v| v.as_str()) else {
            continue;
        };
        let letter = letter_raw.trim().trim_end_matches(':').trim_end_matches('\\');
        if letter.is_empty() {
            continue;
        }
        let mount_str = format!("{letter}:\\");
        let mount_path = Path::new(&mount_str);
        if excluded_paths
            .iter()
            .any(|e| mount_path == e || e.starts_with(mount_path) || mount_path.starts_with(e))
        {
            continue;
        }
        let label = row
            .get("FileSystemLabel")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("USB ({letter}:)"));
        if is_backup_volume_name(&label) {
            continue;
        }
        let total_bytes = row.get("Size").and_then(|v| v.as_u64()).unwrap_or(0);
        let available_bytes = row
            .get("SizeRemaining")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if total_bytes == 0 {
            continue;
        }
        out.push(RemovableDrive {
            name: label,
            path: mount_str,
            available_bytes,
            total_bytes,
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// Parses Linux `/proc/mounts` lines and returns candidate `(device, mount_point)` pairs
/// for mounted writable external/removable USB/SD media (excluding network shares & system mounts).
pub fn parse_linux_mounts(mounts_txt: &str, excluded_paths: &[PathBuf]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in mounts_txt.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }
        let device = parts[0];
        let mount_point = parts[1].replace("\\040", " ").replace("\\011", "\t");
        let fstype = parts[2].to_lowercase();
        let options = parts[3];

        if !device.starts_with("/dev/") {
            continue;
        }
        // Only consider standard removable media mount roots on Linux desktops
        let in_media_root = mount_point.starts_with("/media/")
            || mount_point.starts_with("/run/media/")
            || mount_point.starts_with("/mnt/");
        if !in_media_root {
            continue;
        }
        // Skip network filesystems & read-only/pseudo filesystems
        if matches!(
            fstype.as_str(),
            "cifs" | "smb3" | "nfs" | "nfs4" | "fuse.sshfs" | "squashfs" | "tmpfs" | "iso9660" | "udf"
        ) {
            continue;
        }
        if options.split(',').any(|opt| opt == "ro") {
            continue;
        }

        let mp = Path::new(&mount_point);
        if excluded_paths
            .iter()
            .any(|e| mp == e || e.starts_with(mp) || mp.starts_with(e))
        {
            continue;
        }
        let vol_name = mp
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| mount_point.clone());
        if is_backup_volume_name(&vol_name) {
            continue;
        }
        out.push((device.to_string(), mount_point));
    }
    out
}

/// Lists mounted external writable USB sticks / USB drives / SD cards across macOS, Windows, and Linux.
pub fn list_removable_drives(excluded_paths: &[PathBuf]) -> Vec<RemovableDrive> {
    let mut drives = Vec::new();
    #[cfg(target_os = "macos")]
    {
        let volumes = Path::new("/Volumes");
        if let Ok(entries) = std::fs::read_dir(volumes) {
            for entry in entries.flatten() {
                let path = entry.path();
                // Skip symlink to `/` (typically "Macintosh HD")
                if let Ok(meta) = std::fs::symlink_metadata(&path) {
                    if meta.file_type().is_symlink() {
                        continue;
                    }
                }
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }

                // Query macOS diskutil for physical bus protocol, internal flag, and writability.
                // SMB/NAS network shares fail diskutil info and are cleanly skipped!
                let output = std::process::Command::new("/usr/sbin/diskutil")
                    .args(["info", "-plist"])
                    .arg(&path)
                    .output();
                let Ok(out) = output else {
                    continue;
                };
                if !out.status.success() {
                    continue;
                }
                let plist_xml = String::from_utf8_lossy(&out.stdout);
                let info = parse_diskutil_plist(&plist_xml);
                if !is_usb_export_candidate(&info, &path, excluded_paths) {
                    continue;
                }

                let available_bytes = fs2::available_space(&path).unwrap_or(0);
                let total_bytes = fs2::total_space(&path).unwrap_or(0);
                if total_bytes > 0 {
                    drives.push(RemovableDrive {
                        name: info.volume_name.unwrap_or(name),
                        path: path.to_string_lossy().to_string(),
                        available_bytes,
                        total_bytes,
                    });
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let ps_script = "$vols = @(Get-Disk | Where-Object { $_.BusType -eq 'USB' } | Get-Partition | Get-Volume | Where-Object { $_.DriveLetter } | Select-Object DriveLetter, FileSystemLabel, Size, SizeRemaining); if ($vols.Count -eq 0) { $vols = @(Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=2' | ForEach-Object { [PSCustomObject]@{ DriveLetter = $_.DeviceID; FileSystemLabel = $_.VolumeName; Size = [uint64]$_.Size; SizeRemaining = [uint64]$_.FreeSpace } }) }; $vols | ConvertTo-Json -Compress";
        if let Ok(out) = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", ps_script])
            .output()
        {
            if out.status.success() {
                let json_str = String::from_utf8_lossy(&out.stdout);
                drives = parse_windows_usb_volumes_json(&json_str, excluded_paths);
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(mounts_txt) = std::fs::read_to_string("/proc/mounts") {
            for (_dev, mount_point) in parse_linux_mounts(&mounts_txt, excluded_paths) {
                let path = Path::new(&mount_point);
                if !path.is_dir() {
                    continue;
                }
                let available_bytes = fs2::available_space(path).unwrap_or(0);
                let total_bytes = fs2::total_space(path).unwrap_or(0);
                if total_bytes > 0 {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| mount_point.clone());
                    drives.push(RemovableDrive {
                        name,
                        path: mount_point,
                        available_bytes,
                        total_bytes,
                    });
                }
            }
        }
    }
    drives.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    drives
}

pub fn estimate_album_export(
    db: &Database,
    album_id: i64,
    destination_dir: Option<&Path>,
    quality: &str,
    include_videos: bool,
) -> AppResult<ExportEstimate> {
    let album = db.get_album(album_id)?;
    let items = db.get_album_items(album_id)?;

    let mut photo_count = 0usize;
    let mut video_count = 0usize;
    let mut estimated_bytes = 0u64;
    let mut missing_files = 0usize;

    for item in &items {
        if item.media_type == "video" {
            if !include_videos {
                continue;
            }
            video_count += 1;
            estimated_bytes = estimated_bytes.saturating_add(item.file_size.max(0) as u64);
        } else {
            photo_count += 1;
            let raw_size = item.file_size.max(0) as u64;
            if quality == "full_hd" {
                // Full HD JPEGs are typically ~600 KB - 1.2 MB
                estimated_bytes = estimated_bytes.saturating_add(raw_size.min(1_200_000));
            } else {
                estimated_bytes = estimated_bytes.saturating_add(raw_size);
            }
        }
        if !item.absolute_path().exists() {
            missing_files += 1;
        }
    }

    let available_bytes = destination_dir.and_then(|d| fs2::available_space(d).ok());
    let has_enough_space = match available_bytes {
        Some(avail) => avail > estimated_bytes.saturating_add(16 * 1024 * 1024),
        None => true,
    };

    Ok(ExportEstimate {
        album_name: album.name,
        photo_count,
        video_count,
        estimated_bytes,
        available_bytes,
        has_enough_space,
        missing_files,
    })
}

/// Exports an album in exact persistent order to a folder or USB stick.
/// Strictly read-only on all original NAS files!
pub fn export_album<F>(
    db: &Database,
    options: &ExportOptions,
    cancel_flag: &Arc<AtomicBool>,
    mut on_progress: F,
) -> AppResult<ExportReport>
where
    F: FnMut(ExportProgressEvent),
{
    let album = db.get_album(options.album_id)?;
    let all_items = db.get_album_items(options.album_id)?;

    let items: Vec<MediaItemDto> = all_items
        .into_iter()
        .filter(|i| options.include_videos || i.media_type != "video")
        .collect();

    if items.is_empty() {
        return Err(AppError::InvalidInput(
            "Dieses Album enthält keine Dateien zum Exportieren".into(),
        ));
    }

    let base_dest = PathBuf::from(&options.destination_dir);
    if !base_dest.exists() || !base_dest.is_dir() {
        return Err(AppError::NotFound(format!(
            "Zielordner nicht gefunden: {}",
            options.destination_dir
        )));
    }

    let out_dir = if options.create_subfolder {
        base_dest.join(sanitize_filename(&album.name))
    } else {
        base_dest
    };
    std::fs::create_dir_all(&out_dir)?;

    let total = items.len();
    let pad_width = total.to_string().len().max(3);
    let mut used_names: HashSet<String> = HashSet::new();
    let mut exported_count = 0usize;
    let mut skipped_missing = 0usize;
    let mut total_bytes_written = 0u64;

    for (idx, item) in items.iter().enumerate() {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(AppError::Cancelled);
        }

        on_progress(ExportProgressEvent {
            current: idx + 1,
            total,
            current_filename: item.filename.clone(),
        });

        let src_path = item.absolute_path();
        if !src_path.exists() {
            skipped_missing += 1;
            continue;
        }

        let is_video = item.media_type == "video";
        let needs_reencode_jpeg = !is_video
            && (options.quality == "full_hd"
                || item.user_rotation != 0
                || is_heic(&src_path));

        let mut target_filename = if needs_reencode_jpeg {
            let stem = Path::new(&item.filename)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| item.filename.clone());
            format!("{stem}.jpg")
        } else {
            item.filename.clone()
        };

        if options.prefix_order_numbers {
            target_filename = format!("{:0width$}_{}", idx + 1, target_filename, width = pad_width);
        }

        let target_filename = deduplicate_name(&target_filename, &mut used_names);
        let dest_path = out_dir.join(&target_filename);

        if is_video || !needs_reencode_jpeg {
            // Lossless byte-for-byte copy (never touches original!)
            let copied = std::fs::copy(&src_path, &dest_path)?;
            total_bytes_written = total_bytes_written.saturating_add(copied);
        } else {
            // Read-only load, apply EXIF + non-destructive user rotation, optionally resize to Full HD
            let mut img = if is_heic(&src_path) {
                let tmp = out_dir.join(format!(".tmp_heic_{}.jpg", item.id));
                decode_heic_to_jpeg(
                    &src_path,
                    &tmp,
                    if options.quality == "full_hd" {
                        Some(1920)
                    } else {
                        None
                    },
                )?;
                let tmp_orientation = read_exif_metadata(&tmp).orientation;
                let loaded = image::open(&tmp)
                    .map_err(|e| AppError::Image(format!("HEIC export {}: {e}", item.filename)))?;
                let _ = std::fs::remove_file(&tmp);
                apply_exif_orientation(loaded, tmp_orientation)
            } else {
                let orientation = if item.width.is_none() {
                    read_exif_metadata(&src_path).orientation
                } else {
                    item.exif_orientation
                };
                let loaded = image::open(&src_path)
                    .map_err(|e| AppError::Image(format!("Bild export {}: {e}", item.filename)))?;
                apply_exif_orientation(loaded, orientation)
            };

            img = apply_user_rotation(img, item.user_rotation);

            if options.quality == "full_hd" && (img.width() > 1920 || img.height() > 1920) {
                img = img.resize(1920, 1920, FilterType::Lanczos3);
            }

            let quality_val = if options.quality == "full_hd" { 88 } else { 94 };
            let out_file = File::create(&dest_path)?;
            let mut writer = BufWriter::new(out_file);
            let mut encoder = JpegEncoder::new_with_quality(&mut writer, quality_val);
            encoder
                .encode_image(&img.to_rgb8())
                .map_err(|e| AppError::Image(format!("JPEG schreiben {}: {e}", item.filename)))?;
            drop(writer);
            if let Ok(meta) = std::fs::metadata(&dest_path) {
                total_bytes_written = total_bytes_written.saturating_add(meta.len());
            }
        }

        // If the user overrode this item's date in PhotoHaus, stamp the exported copy's
        // modification time (strictly never modifying the NAS original).
        if let Some(ref override_iso) = item.user_taken_at {
            stamp_exported_file_time(&dest_path, override_iso);
        }

        exported_count += 1;
    }

    Ok(ExportReport {
        output_dir: out_dir.to_string_lossy().to_string(),
        exported_count,
        skipped_missing,
        total_bytes_written,
    })
}

fn stamp_exported_file_time(dest_path: &Path, local_iso: &str) {
    use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone};
    let naive = NaiveDateTime::parse_from_str(local_iso, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(local_iso, "%Y-%m-%dT%H:%M"))
        .or_else(|_| {
            NaiveDate::parse_from_str(&local_iso[..local_iso.len().min(10)], "%Y-%m-%d")
                .map(|d| d.and_hms_opt(12, 0, 0).unwrap())
        });
    if let Ok(ndt) = naive {
        if let Some(local_dt) = Local.from_local_datetime(&ndt).earliest() {
            let secs = local_dt.timestamp();
            if secs > 0 {
                let st = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs as u64);
                if let Ok(file) = std::fs::OpenOptions::new().write(true).open(dest_path) {
                    let _ = file.set_modified(st);
                }
            }
        }
    }
}

pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .collect();
    if cleaned.is_empty() {
        "PhotoHaus_Album".to_string()
    } else {
        cleaned
    }
}

fn deduplicate_name(candidate: &str, used: &mut HashSet<String>) -> String {
    let key = candidate.to_lowercase();
    if used.insert(key) {
        return candidate.to_string();
    }
    let path = Path::new(candidate);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| candidate.to_string());
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();

    for n in 2..10_000 {
        let next = format!("{stem}_{n}{ext}");
        if used.insert(next.to_lowercase()) {
            return next;
        }
    }
    candidate.to_string()
}
