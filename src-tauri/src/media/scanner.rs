use crate::db::{is_root_online, Database};
use crate::error::{AppError, AppResult};
use crate::picasa::normalize_key;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub roots_scanned: usize,
    pub roots_offline: Vec<String>,
    pub new_files: usize,
    pub updated_files: usize,
    pub skipped_unchanged: usize,
    pub total_seen: usize,
}

pub fn is_ignored_dir(name: &str) -> bool {
    let lower = name.to_lowercase();
    matches!(
        lower.as_str(),
        ".picasaoriginals"
            | "originals"
            | "@eadir"
            | "#recycle"
            | ".trash"
            | ".trashes"
            | ".spotlight-v100"
            | ".fseventsd"
            | "$recycle.bin"
            | "system volume information"
            | "_photohaus_backup"
            | "_photohaus_updates"
    ) || (name.starts_with('.') && name.len() > 1)
}

pub fn classify_extension(path: &Path) -> Option<&'static str> {
    let fname = path.file_name()?.to_string_lossy();
    if fname.starts_with("._") || fname.starts_with('.') {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "tiff" | "tif" | "bmp" | "gif" | "webp" | "heic" | "heif" => {
            Some("photo")
        }
        "mp4" | "mov" | "m4v" | "avi" | "mpg" | "mpeg" | "wmv" | "3gp" | "mts" | "m2ts" => {
            Some("video")
        }
        _ => None,
    }
}

pub fn is_heic(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_lowercase().as_str(), "heic" | "heif"))
        .unwrap_or(false)
}

#[derive(Default)]
struct ExifExtract {
    orientation: i32,
    taken_at: Option<String>,
    caption: Option<String>,
}

fn read_exif_metadata(path: &Path) -> ExifExtract {
    let mut out = ExifExtract {
        orientation: 1,
        taken_at: None,
        caption: None,
    };

    let Ok(file) = File::open(path) else {
        return out;
    };
    let mut reader = BufReader::new(file);
    let Ok(exif) = exif::Reader::new().read_from_container(&mut reader) else {
        return out;
    };

    if let Some(field) = exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY) {
        if let Some(v) = field.value.get_uint(0) {
            if (1..=8).contains(&v) {
                out.orientation = v as i32;
            }
        }
    }

    for tag in [exif::Tag::DateTimeOriginal, exif::Tag::DateTimeDigitized, exif::Tag::DateTime] {
        if let Some(field) = exif.get_field(tag, exif::In::PRIMARY) {
            let raw = field.display_value().to_string();
            if let Some(iso) = normalize_exif_datetime(&raw) {
                out.taken_at = Some(iso);
                break;
            }
        }
    }

    if let Some(field) = exif.get_field(exif::Tag::ImageDescription, exif::In::PRIMARY) {
        let desc = field.display_value().to_string();
        let cleaned = desc.trim().trim_matches('"').trim().to_string();
        if !cleaned.is_empty() && cleaned != "OLYMPUS DIGITAL CAMERA" && cleaned != "SONY DSC" {
            out.caption = Some(cleaned);
        }
    }

    out
}

fn normalize_exif_datetime(raw: &str) -> Option<String> {
    let cleaned = raw.trim().trim_matches('"');
    // Handles "2020:09:14 10:22:31" or "2020-09-14 10:22:31"
    if cleaned.len() < 10 {
        return None;
    }
    let date_part = cleaned[0..10].replace(':', "-");
    if !date_part[0..4].chars().all(|c| c.is_ascii_digit()) || date_part.starts_with("0000") {
        return None;
    }
    if cleaned.len() >= 19 {
        let time_part = &cleaned[11..19];
        Some(format!("{date_part}T{time_part}"))
    } else {
        Some(date_part)
    }
}

/// Scans a single library root incrementally and strictly read-only.
/// If the NAS root is offline/unmounted, returns `AppError::RootOffline` without deleting ANY rows!
pub fn scan_root_into_db(db: &Database, root_id: i64, root_path: &Path) -> AppResult<ScanSummary> {
    if !is_root_online(root_path) {
        return Err(AppError::RootOffline(
            root_path.to_string_lossy().to_string(),
        ));
    }

    // Preload existing `(rel_path) -> (id, file_size, file_mtime)` so unchanged files skip EXIF I/O over SMB!
    let existing: HashMap<String, (i64, i64, i64)> = db.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT rel_path, id, file_size, file_mtime FROM media_items WHERE root_id = ?1",
        )?;
        let mut map = HashMap::new();
        let rows = stmt.query_map(params![root_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?;
        for row in rows.flatten() {
            map.insert(row.0, (row.1, row.2, row.3));
        }
        Ok(map)
    })?;

    // Track `.cxf` stems per folder so rendered collage `.jpg`s are automatically classified as `collage`
    let mut cxf_stems: HashSet<(PathBuf, String)> = HashSet::new();
    let mut discovered_dirs: Vec<(String, String, i64)> = Vec::new(); // (rel_path, name, mtime)
    let mut discovered_files: Vec<(PathBuf, String, String, String, i64, i64)> = Vec::new();

    let root_name = root_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| root_path.to_string_lossy().to_string());
    let root_mtime = dir_mtime_secs(root_path);
    discovered_dirs.push((String::new(), root_name, root_mtime));

    for entry in WalkDir::new(root_path)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            if e.file_type().is_dir() {
                return !is_ignored_dir(e.file_name().to_string_lossy().as_ref());
            }
            true
        })
    {
        let Ok(entry) = entry else { continue };
        let path = entry.path();

        if entry.file_type().is_dir() {
            if entry.depth() > 0 {
                if let Ok(rel) = path.strip_prefix(root_path) {
                    let rel_posix = to_posix_rel(rel);
                    let name = entry.file_name().to_string_lossy().to_string();
                    discovered_dirs.push((rel_posix, name, dir_mtime_secs(path)));
                }
            }
            continue;
        }

        if !entry.file_type().is_file() {
            continue;
        }

        let fname = entry.file_name().to_string_lossy();
        if fname.to_lowercase().ends_with(".cxf") {
            if let (Some(parent), Some(stem)) = (path.parent(), path.file_stem()) {
                cxf_stems.insert((parent.to_path_buf(), normalize_key(&stem.to_string_lossy())));
            }
            continue;
        }

        let Some(mtype) = classify_extension(path) else {
            continue;
        };

        let Ok(meta) = entry.metadata() else { continue };
        let file_size = meta.len() as i64;
        let file_mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let Ok(rel) = path.strip_prefix(root_path) else {
            continue;
        };
        let rel_posix = to_posix_rel(rel);
        let rel_dir = rel
            .parent()
            .map(to_posix_rel)
            .unwrap_or_default();

        discovered_files.push((
            path.to_path_buf(),
            rel_posix,
            rel_dir,
            mtype.to_string(),
            file_size,
            file_mtime,
        ));
    }

    // Sort directories by depth so parents always exist before children
    discovered_dirs.sort_by_key(|(rel, _, _)| rel.matches('/').count() + if rel.is_empty() { 0 } else { 1 });

    let mut summary = ScanSummary {
        roots_scanned: 1,
        total_seen: discovered_files.len(),
        ..Default::default()
    };

    db.with_conn(|conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

        // Upsert folders
        let mut folder_id_by_rel: HashMap<String, i64> = HashMap::new();
        for (rel_path, name, mtime) in &discovered_dirs {
            let parent_rel = if rel_path.is_empty() {
                None
            } else if let Some((p, _)) = rel_path.rsplit_once('/') {
                Some(p.to_string())
            } else {
                Some(String::new())
            };
            let parent_id = parent_rel.and_then(|p| folder_id_by_rel.get(&p).copied());

            tx.execute(
                "INSERT INTO folders (root_id, rel_path, parent_id, name, dir_mtime)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(root_id, rel_path) DO UPDATE SET
                    parent_id = excluded.parent_id,
                    name = excluded.name,
                    dir_mtime = excluded.dir_mtime",
                params![root_id, rel_path, parent_id, name, mtime],
            )?;
            let fid: i64 = tx.query_row(
                "SELECT id FROM folders WHERE root_id = ?1 AND rel_path = ?2",
                params![root_id, rel_path],
                |r| r.get(0),
            )?;
            folder_id_by_rel.insert(rel_path.clone(), fid);
        }

        // Upsert media items
        let mut seen_rel_paths: HashSet<String> = HashSet::with_capacity(discovered_files.len());
        for (abs_path, rel_posix, rel_dir, mut mtype, file_size, file_mtime) in discovered_files {
            seen_rel_paths.insert(rel_posix.clone());

            // Upgrade photo to collage if a sibling .cxf exists
            if mtype == "photo" {
                if let (Some(parent), Some(stem)) = (abs_path.parent(), abs_path.file_stem()) {
                    if cxf_stems.contains(&(parent.to_path_buf(), normalize_key(&stem.to_string_lossy()))) {
                        mtype = "collage".to_string();
                    }
                }
            }

            if let Some(&(existing_id, old_size, old_mtime)) = existing.get(&rel_posix) {
                if old_size == file_size && old_mtime == file_mtime {
                    // Ensure not flagged missing if it returned online
                    tx.execute(
                        "UPDATE media_items SET missing_on_disk = 0 WHERE id = ?1 AND missing_on_disk != 0",
                        params![existing_id],
                    )?;
                    summary.skipped_unchanged += 1;
                    continue;
                }
                // File changed on disk: update metadata & mark thumbnail pending
                let exif_data = if mtype != "video" && !is_heic(&abs_path) {
                    read_exif_metadata(&abs_path)
                } else {
                    ExifExtract { orientation: 1, ..Default::default() }
                };
                tx.execute(
                    "UPDATE media_items
                     SET file_size = ?1, file_mtime = ?2, exif_orientation = ?3,
                         taken_at = COALESCE(?4, taken_at), thumb_status = 'pending', missing_on_disk = 0
                     WHERE id = ?5",
                    params![file_size, file_mtime, exif_data.orientation, exif_data.taken_at, existing_id],
                )?;
                summary.updated_files += 1;
                continue;
            }

            // Brand new file
            let folder_id = *folder_id_by_rel
                .get(&rel_dir)
                .or_else(|| folder_id_by_rel.get(""))
                .ok_or_else(|| AppError::NotFound(format!("Ordner {rel_dir}")))?;
            let filename = abs_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();

            let exif_data = if mtype != "video" && !is_heic(&abs_path) {
                read_exif_metadata(&abs_path)
            } else {
                ExifExtract {
                    orientation: 1,
                    ..Default::default()
                }
            };

            let fallback_date = DateTime::<Utc>::from_timestamp(file_mtime, 0)
                .map(|dt| dt.format("%Y-%m-%dT%H:%M:%S").to_string());
            let taken_at = exif_data.taken_at.or(fallback_date);
            let caption = exif_data.caption.unwrap_or_default();

            tx.execute(
                "INSERT INTO media_items (
                    root_id, folder_id, rel_path, filename, media_type,
                    file_size, file_mtime, taken_at, exif_orientation, caption, thumb_status, missing_on_disk
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'pending', 0)",
                params![
                    root_id,
                    folder_id,
                    rel_posix,
                    filename,
                    mtype,
                    file_size,
                    file_mtime,
                    taken_at,
                    exif_data.orientation,
                    caption
                ],
            )?;
            summary.new_files += 1;
        }

        // Only mark missing_on_disk = 1 (NEVER delete!) if the root had files and a previously known file vanished
        if !seen_rel_paths.is_empty() {
            for (rel_path, &(mid, _, _)) in &existing {
                if !seen_rel_paths.contains(rel_path) {
                    let is_still_there: Option<i32> = tx
                        .query_row(
                            "SELECT missing_on_disk FROM media_items WHERE id = ?1",
                            params![mid],
                            |r| r.get(0),
                        )
                        .optional()?;
                    if is_still_there == Some(0) {
                        tx.execute(
                            "UPDATE media_items SET missing_on_disk = 1 WHERE id = ?1",
                            params![mid],
                        )?;
                    }
                }
            }
        }

        tx.commit()?;
        Ok(())
    })?;

    db.mark_root_scanned(root_id)?;
    Ok(summary)
}

pub fn scan_all_roots(db: &Database) -> AppResult<ScanSummary> {
    let roots = db.list_roots()?;
    let mut total = ScanSummary::default();
    for root in roots {
        let p = PathBuf::from(&root.path);
        match scan_root_into_db(db, root.id, &p) {
            Ok(part) => {
                total.roots_scanned += part.roots_scanned;
                total.new_files += part.new_files;
                total.updated_files += part.updated_files;
                total.skipped_unchanged += part.skipped_unchanged;
                total.total_seen += part.total_seen;
            }
            Err(AppError::RootOffline(_)) => {
                total.roots_offline.push(root.path);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(total)
}

fn dir_mtime_secs(path: &Path) -> i64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn to_posix_rel(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("/")
}
