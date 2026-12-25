use crate::db::media::MediaItemDto;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::media::ffmpeg::decode_heic_to_jpeg;
use crate::media::scanner::{is_heic, read_exif_metadata};
use crate::media::thumbnails::{apply_exif_orientation, apply_user_rotation};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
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

/// Lists mounted removable drives / external volumes on macOS (`/Volumes/*`, excluding boot disk).
pub fn list_removable_drives() -> Vec<RemovableDrive> {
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
                let available_bytes = fs2::available_space(&path).unwrap_or(0);
                let total_bytes = fs2::total_space(&path).unwrap_or(0);
                if total_bytes > 0 {
                    drives.push(RemovableDrive {
                        name,
                        path: path.to_string_lossy().to_string(),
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
                let loaded = image::open(&tmp)
                    .map_err(|e| AppError::Image(format!("HEIC export {}: {e}", item.filename)))?;
                let _ = std::fs::remove_file(&tmp);
                loaded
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

        exported_count += 1;
    }

    Ok(ExportReport {
        output_dir: out_dir.to_string_lossy().to_string(),
        exported_count,
        skipped_missing,
        total_bytes_written,
    })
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
