use crate::db::{is_root_online, Database};
use crate::error::{AppError, AppResult};
use crate::picasa::normalize_key;
use chrono::{DateTime, Local, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub roots_scanned: usize,
    pub roots_offline: Vec<String>,
    pub new_files: usize,
    pub updated_files: usize,
    pub removed_files: usize,
    pub skipped_unchanged: usize,
    pub folders_checked: usize,
    pub folders_changed: usize,
    pub total_seen: usize,
    pub io_errors: Vec<String>,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryUpdatedEvent {
    pub new_files: usize,
    pub updated_files: usize,
    pub removed_files: usize,
    pub new_media_ids: Vec<i64>,
}

#[derive(Debug, Default)]
pub struct ScanOutcome {
    pub summary: ScanSummary,
    pub new_media_ids: Vec<i64>,
    pub removed_media_ids: Vec<i64>,
}

#[derive(Debug, Clone)]
pub struct WalkedDir {
    pub rel_path: String,
    pub name: String,
    pub mtime: i64,
}

#[derive(Debug, Clone)]
pub struct WalkedMediaFile {
    pub abs_path: PathBuf,
    pub rel_posix: String,
    pub rel_dir: String,
    pub media_type: String,
    pub file_size: i64,
    pub file_mtime: i64,
}

#[derive(Debug, Default)]
pub struct WalkedRoot {
    pub dirs: Vec<WalkedDir>,
    pub media_files: Vec<WalkedMediaFile>,
    pub ini_files: Vec<PathBuf>,
    pub cxf_files: Vec<PathBuf>,
    pub io_errors: Vec<String>,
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

#[derive(Debug, Default, Clone)]
pub struct ExifExtract {
    pub orientation: i32,
    pub taken_at: Option<String>,
    pub caption: Option<String>,
}

/// Formats a Unix `file_mtime` timestamp in the user's local timezone (used only as a
/// last-resort fallback when no EXIF / video / CXF capture timestamp exists).
pub fn format_mtime_local(file_mtime: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp(file_mtime, 0)
        .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%dT%H:%M:%S").to_string())
}

/// Reads EXIF orientation, capture date, and ImageDescription from a photo file.
/// Called lazily when opening a file for thumbnailing, exporting, or background date backfill.
pub fn read_exif_metadata(path: &Path) -> ExifExtract {
    let mut out = ExifExtract {
        orientation: 1,
        taken_at: None,
        caption: None,
    };

    if let Ok(file) = File::open(path) {
        let mut reader = BufReader::new(file);
        if let Ok(exif) = exif::Reader::new().read_from_container(&mut reader) {
            if let Some(field) = exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY) {
                if let Some(v) = field.value.get_uint(0) {
                    if (1..=8).contains(&v) {
                        out.orientation = v as i32;
                    }
                }
            }

            for tag in [
                exif::Tag::DateTimeOriginal,
                exif::Tag::DateTimeDigitized,
                exif::Tag::DateTime,
            ] {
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
        }
    }

    // macOS fallback for HEIC/HEIF containers where kamadak-exif misses the capture date:
    // `sips -g creation` reads the embedded EXIF creation date without decoding pixels.
    #[cfg(target_os = "macos")]
    if out.taken_at.is_none() && is_heic(path) {
        if let Ok(output) = std::process::Command::new("/usr/bin/sips")
            .args(["-g", "creation"])
            .arg(path)
            .output()
        {
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                for line in stdout.lines() {
                    if let Some((_, val)) = line.split_once("creation:") {
                        if let Some(iso) = normalize_exif_datetime(val.trim()) {
                            out.taken_at = Some(iso);
                            break;
                        }
                    }
                }
            }
        }
    }

    out
}

fn normalize_exif_datetime(raw: &str) -> Option<String> {
    let cleaned = raw.trim().trim_matches('"');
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

fn read_dir_with_retry(dir: &Path, cancel: Option<&AtomicBool>) -> std::io::Result<Vec<std::fs::DirEntry>> {
    let mut last_err = None;
    for attempt in 0..3 {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "Abgebrochen",
            ));
        }
        match std::fs::read_dir(dir) {
            Ok(rd) => {
                let mut entries = Vec::new();
                let mut entry_err = None;
                for item in rd {
                    match item {
                        Ok(e) => entries.push(e),
                        Err(e) => {
                            entry_err = Some(e);
                            break;
                        }
                    }
                }
                if let Some(e) = entry_err {
                    last_err = Some(e);
                } else {
                    return Ok(entries);
                }
            }
            Err(e) => {
                last_err = Some(e);
            }
        }
        if attempt < 2 {
            std::thread::sleep(Duration::from_millis(300 * (attempt as u64 + 1)));
        }
    }
    Err(last_err.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::Other, "Ordner nicht lesbar")
    }))
}

/// Full single-pass resilient walk used for initial Picasa import & Settings Deep Verify.
pub fn walk_root_resilient<F>(root_path: &Path, mut on_progress: F) -> AppResult<WalkedRoot>
where
    F: FnMut(usize, usize, &str),
{
    walk_root_resilient_cancellable(root_path, None, &mut on_progress)
}

pub fn walk_root_resilient_cancellable<F>(
    root_path: &Path,
    cancel: Option<&AtomicBool>,
    on_progress: &mut F,
) -> AppResult<WalkedRoot>
where
    F: FnMut(usize, usize, &str),
{
    if !is_root_online(root_path) {
        return Err(AppError::RootOffline(
            root_path.to_string_lossy().to_string(),
        ));
    }

    let mut result = WalkedRoot::default();
    let root_name = root_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| root_path.to_string_lossy().to_string());
    result.dirs.push(WalkedDir {
        rel_path: String::new(),
        name: root_name,
        mtime: dir_mtime_secs(root_path),
    });

    let mut queue: VecDeque<(PathBuf, String)> = VecDeque::new();
    queue.push_back((root_path.to_path_buf(), String::new()));

    let mut consecutive_io_errors = 0usize;
    let mut last_reported_files = 0usize;

    while let Some((dir_path, rel_dir)) = queue.pop_front() {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            return Err(AppError::Cancelled);
        }

        let entries = match read_dir_with_retry(&dir_path, cancel) {
            Ok(e) => {
                consecutive_io_errors = 0;
                e
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {
                return Err(AppError::Cancelled);
            }
            Err(err) => {
                consecutive_io_errors += 1;
                result.io_errors.push(format!(
                    "{}: {err}",
                    if rel_dir.is_empty() {
                        root_path.to_string_lossy().to_string()
                    } else {
                        rel_dir.clone()
                    }
                ));
                if consecutive_io_errors >= 5 || !is_root_online(root_path) {
                    return Err(AppError::RootOffline(format!(
                        "Netzwerkverbindung während des Scannens unterbrochen ({} Dateien bisher gefunden): {}",
                        result.media_files.len(),
                        root_path.display()
                    )));
                }
                continue;
            }
        };

        for entry in entries {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }

            let fname_os = entry.file_name();
            let fname = fname_os.to_string_lossy();
            let path = entry.path();

            if ft.is_dir() {
                if is_ignored_dir(&fname) {
                    continue;
                }
                let child_rel = if rel_dir.is_empty() {
                    fname.to_string()
                } else {
                    format!("{rel_dir}/{fname}")
                };
                let mtime = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                result.dirs.push(WalkedDir {
                    rel_path: child_rel.clone(),
                    name: fname.to_string(),
                    mtime,
                });
                queue.push_back((path, child_rel));
                continue;
            }

            if !ft.is_file() {
                continue;
            }

            let fname_lower = fname.to_lowercase();
            if fname_lower == ".picasa.ini" || fname_lower == "picasa.ini" {
                result.ini_files.push(path);
                continue;
            }
            if fname_lower.ends_with(".cxf") {
                result.cxf_files.push(path);
                continue;
            }

            let Some(mtype) = classify_extension(&path) else {
                continue;
            };

            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let file_size = meta.len() as i64;
            let file_mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);

            let rel_posix = if rel_dir.is_empty() {
                fname.to_string()
            } else {
                format!("{rel_dir}/{fname}")
            };

            result.media_files.push(WalkedMediaFile {
                abs_path: path,
                rel_posix,
                rel_dir: rel_dir.clone(),
                media_type: mtype.to_string(),
                file_size,
                file_mtime,
            });
        }

        if result.media_files.len() >= last_reported_files + 250 || result.dirs.len() % 25 == 0 {
            last_reported_files = result.media_files.len();
            on_progress(result.dirs.len(), result.media_files.len(), &rel_dir);
        }
    }

    on_progress(result.dirs.len(), result.media_files.len(), "");
    Ok(result)
}

/// Ultra-fast `dir_mtime`-guided incremental scanner for 90,000+ SMB photos:
/// - Only calls `stat()` on known folders (~400 calls -> ~1-3 seconds total).
/// - Completely skips `readdir()` and file `stat()` on unchanged folders!
/// - Only inspects folders whose `dir_mtime` actually changed (plus any newly discovered subtrees).
/// - Checks `cancel` on every folder so closing the app or clicking Cancel exits immediately (<50ms).
pub fn scan_root_fast(
    db: &Database,
    root_id: i64,
    root_path: &Path,
    only_hot_folders: bool,
    cancel: Option<&AtomicBool>,
) -> AppResult<ScanOutcome> {
    if !is_root_online(root_path) {
        return Err(AppError::RootOffline(
            root_path.to_string_lossy().to_string(),
        ));
    }

    // Load known folders from local SQLite (<2ms)
    let known_folders: Vec<(i64, String, Option<i64>, bool)> = db.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, rel_path, dir_mtime, pinned FROM folders WHERE root_id = ?1 ORDER BY rel_path ASC",
        )?;
        let rows = stmt
            .query_map(params![root_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, i32>(3)? != 0,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })?;

    // Brand-new root with no catalogued folders yet -> do full initial walk
    if known_folders.is_empty() {
        let walked = walk_root_resilient_cancellable(root_path, cancel, &mut |_, _, _| {})?;
        let (summary, removed_media_ids) =
            ingest_walked_root_into_db(db, root_id, root_path, &walked, |_, _| {})?;
        return Ok(ScanOutcome {
            summary,
            new_media_ids: vec![],
            removed_media_ids,
        });
    }

    // Build set of folders to check:
    // - Full fast scan: every known folder (1 stat each, skipping unchanged folders completely!)
    // - Live hot-folder poll: pinned folders + root & depth<=1 folders (e.g. `2026/`) + top 5 newest folders
    let hot_ids: HashSet<i64> = if only_hot_folders {
        let mut set: HashSet<i64> = known_folders
            .iter()
            .filter(|(_, rel, _, pinned)| *pinned || rel.is_empty() || !rel.contains('/'))
            .map(|(id, _, _, _)| *id)
            .collect();
        if let Ok(recent) = db.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT folder_id FROM media_items WHERE root_id = ?1
                 GROUP BY folder_id ORDER BY MAX(taken_at) DESC LIMIT 5",
            )?;
            let ids = stmt
                .query_map(params![root_id], |r| r.get::<_, i64>(0))?
                .collect::<Result<Vec<i64>, _>>()?;
            Ok(ids)
        }) {
            set.extend(recent);
        }
        set
    } else {
        HashSet::new()
    };

    let known_rel_set: HashSet<String> = known_folders.iter().map(|(_, r, _, _)| r.clone()).collect();
    let mut folder_id_by_rel: HashMap<String, i64> = known_folders
        .iter()
        .map(|(id, r, _, _)| (r.clone(), *id))
        .collect();

    let mut summary = ScanSummary {
        roots_scanned: 1,
        ..Default::default()
    };
    let mut all_new_media_ids = Vec::new();
    let mut all_removed_media_ids = Vec::new();

    // Queue of `(rel_path, is_brand_new_subtree)` folders that actually changed and need `readdir`
    let mut dirs_to_scan: VecDeque<(String, bool)> = VecDeque::new();

    for (fid, rel_path, stored_mtime, _pinned) in &known_folders {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            summary.cancelled = true;
            return Ok(ScanOutcome {
                summary,
                new_media_ids: all_new_media_ids,
                removed_media_ids: all_removed_media_ids,
            });
        }
        if only_hot_folders && !hot_ids.contains(fid) {
            continue;
        }
        summary.folders_checked += 1;

        let abs_dir = if rel_path.is_empty() {
            root_path.to_path_buf()
        } else {
            root_path.join(rel_path)
        };

        let meta = match std::fs::metadata(&abs_dir) {
            Ok(m) => m,
            Err(err) => {
                if !is_root_online(root_path) {
                    return Err(AppError::RootOffline(
                        root_path.to_string_lossy().to_string(),
                    ));
                }
                // If this subfolder itself was genuinely deleted while the NAS root & parent stay online,
                // prune the vanished folder and its media rows cleanly.
                if err.kind() == std::io::ErrorKind::NotFound
                    && !rel_path.is_empty()
                    && abs_dir.parent().map(|p| p.exists()).unwrap_or(false)
                    && is_root_online(root_path)
                {
                    let deleted_ids: Vec<i64> = db.with_conn(|conn| {
                        let mut stmt = conn
                            .prepare("SELECT id FROM media_items WHERE folder_id = ?1")?;
                        let ids = stmt
                            .query_map(params![fid], |r| r.get::<_, i64>(0))?
                            .collect::<Result<Vec<i64>, _>>()?;
                        conn.execute("DELETE FROM folders WHERE id = ?1", params![fid])?;
                        Ok(ids)
                    })?;
                    summary.removed_files += deleted_ids.len();
                    all_removed_media_ids.extend(deleted_ids);
                }
                continue;
            }
        };

        let disk_mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        if stored_mtime == &Some(disk_mtime) && disk_mtime > 0 {
            // Unchanged folder -> ZERO readdir, ZERO file stats!
            continue;
        }

        dirs_to_scan.push_back((rel_path.clone(), false));
    }

    // Now scan ONLY the folders whose `dir_mtime` changed + any newly discovered subdirectories
    let mut visited_scan: HashSet<String> = HashSet::new();
    while let Some((rel_dir, is_new_subtree)) = dirs_to_scan.pop_front() {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            summary.cancelled = true;
            return Ok(ScanOutcome {
                summary,
                new_media_ids: all_new_media_ids,
                removed_media_ids: all_removed_media_ids,
            });
        }
        if !visited_scan.insert(rel_dir.clone()) {
            continue;
        }

        let abs_dir = if rel_dir.is_empty() {
            root_path.to_path_buf()
        } else {
            root_path.join(&rel_dir)
        };
        let disk_mtime = dir_mtime_secs(&abs_dir);

        let entries = match read_dir_with_retry(&abs_dir, cancel) {
            Ok(e) => e,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {
                summary.cancelled = true;
                return Ok(ScanOutcome {
                    summary,
                    new_media_ids: all_new_media_ids,
                    removed_media_ids: all_removed_media_ids,
                });
            }
            Err(err) => {
                summary.io_errors.push(format!("{rel_dir}: {err}"));
                continue;
            }
        };

        summary.folders_changed += 1;

        // Ensure this folder row exists in DB
        let folder_id = ensure_folder_in_db(db, root_id, root_path, &rel_dir, disk_mtime, &mut folder_id_by_rel)?;

        // Load existing items ONLY for this single folder (tiny query!)
        let existing_in_folder: HashMap<String, (i64, i64, i64)> = db.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT rel_path, id, file_size, file_mtime FROM media_items WHERE folder_id = ?1",
            )?;
            let mut map = HashMap::new();
            let rows = stmt.query_map(params![folder_id], |r| {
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

        let mut cxf_stems: HashSet<String> = HashSet::new();
        let mut media_entries: Vec<(PathBuf, String, String, i64, i64)> = Vec::new();

        for entry in entries {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let fname_os = entry.file_name();
            let fname = fname_os.to_string_lossy();
            let path = entry.path();

            if ft.is_dir() {
                if is_ignored_dir(&fname) {
                    continue;
                }
                let child_rel = if rel_dir.is_empty() {
                    fname.to_string()
                } else {
                    format!("{rel_dir}/{fname}")
                };
                // Recurse into any brand-new child subdirectory (or everything inside a newly created subtree)
                if is_new_subtree || !known_rel_set.contains(&child_rel) {
                    dirs_to_scan.push_back((child_rel, true));
                }
                continue;
            }

            if !ft.is_file() {
                continue;
            }
            if fname.to_lowercase().ends_with(".cxf") {
                if let Some(stem) = path.file_stem() {
                    cxf_stems.insert(normalize_key(&stem.to_string_lossy()));
                }
                continue;
            }
            let Some(mtype) = classify_extension(&path) else {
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
            let rel_posix = if rel_dir.is_empty() {
                fname.to_string()
            } else {
                format!("{rel_dir}/{fname}")
            };
            media_entries.push((path, rel_posix, mtype.to_string(), file_size, file_mtime));
        }

        // Upsert files for this single changed folder & safely remove files deleted from disk
        let mut seen_in_folder: HashSet<String> = HashSet::with_capacity(media_entries.len());
        db.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mut insert_stmt = tx.prepare(
                "INSERT INTO media_items (
                    root_id, folder_id, rel_path, filename, media_type,
                    file_size, file_mtime, taken_at, exif_orientation, caption, thumb_status, missing_on_disk
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, '', 'pending', 0)",
            )?;
            let mut update_stmt = tx.prepare(
                "UPDATE media_items
                 SET file_size = ?1, file_mtime = ?2, thumb_status = 'pending', missing_on_disk = 0,
                     width = NULL, height = NULL
                 WHERE id = ?3",
            )?;

            for (abs_path, rel_posix, mut mtype, file_size, file_mtime) in media_entries {
                seen_in_folder.insert(rel_posix.clone());
                summary.total_seen += 1;
                if mtype == "photo" {
                    if let Some(stem) = abs_path.file_stem() {
                        if cxf_stems.contains(&normalize_key(&stem.to_string_lossy())) {
                            mtype = "collage".to_string();
                        }
                    }
                }
                if let Some(&(existing_id, old_size, old_mtime)) = existing_in_folder.get(&rel_posix) {
                    if old_size == file_size && old_mtime == file_mtime {
                        summary.skipped_unchanged += 1;
                    } else {
                        update_stmt.execute(params![file_size, file_mtime, existing_id])?;
                        summary.updated_files += 1;
                    }
                } else {
                    let filename = abs_path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let fallback_date = format_mtime_local(file_mtime);
                    insert_stmt.execute(params![
                        root_id,
                        folder_id,
                        rel_posix,
                        filename,
                        mtype,
                        file_size,
                        file_mtime,
                        fallback_date,
                    ])?;
                    all_new_media_ids.push(tx.last_insert_rowid());
                    summary.new_files += 1;
                }
            }

            // Double-checked safe deletion: only remove entries that disappeared from an online folder
            // and are independently verified missing on disk while the NAS root remains online.
            if !existing_in_folder.is_empty() && is_root_online(root_path) && abs_dir.exists() {
                let mut del_stmt = tx.prepare("DELETE FROM media_items WHERE id = ?1")?;
                for (rel_path, &(mid, _, _)) in &existing_in_folder {
                    if !seen_in_folder.contains(rel_path) {
                        let abs_file = root_path.join(rel_path);
                        if !abs_file.exists() && is_root_online(root_path) {
                            del_stmt.execute(params![mid])?;
                            all_removed_media_ids.push(mid);
                            summary.removed_files += 1;
                        }
                    }
                }
            }

            // Record updated dir_mtime so subsequent scans skip this folder cleanly
            tx.execute(
                "UPDATE folders SET dir_mtime = ?1 WHERE id = ?2",
                params![disk_mtime, folder_id],
            )?;

            drop(insert_stmt);
            drop(update_stmt);
            tx.commit()?;
            Ok(())
        })?;
    }

    if !only_hot_folders && !summary.cancelled {
        db.mark_root_scanned(root_id)?;
    }

    Ok(ScanOutcome {
        summary,
        new_media_ids: all_new_media_ids,
        removed_media_ids: all_removed_media_ids,
    })
}

fn ensure_folder_in_db(
    db: &Database,
    root_id: i64,
    root_path: &Path,
    rel_dir: &str,
    disk_mtime: i64,
    folder_id_by_rel: &mut HashMap<String, i64>,
) -> AppResult<i64> {
    if let Some(&id) = folder_id_by_rel.get(rel_dir) {
        return Ok(id);
    }
    let parent_id = if rel_dir.is_empty() {
        None
    } else if let Some((parent_rel, _)) = rel_dir.rsplit_once('/') {
        let p_abs = root_path.join(parent_rel);
        Some(ensure_folder_in_db(
            db,
            root_id,
            root_path,
            parent_rel,
            dir_mtime_secs(&p_abs),
            folder_id_by_rel,
        )?)
    } else {
        Some(ensure_folder_in_db(
            db,
            root_id,
            root_path,
            "",
            dir_mtime_secs(root_path),
            folder_id_by_rel,
        )?)
    };

    let name = if rel_dir.is_empty() {
        root_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| root_path.to_string_lossy().to_string())
    } else {
        rel_dir
            .rsplit_once('/')
            .map(|(_, leaf)| leaf.to_string())
            .unwrap_or_else(|| rel_dir.to_string())
    };

    let fid = db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO folders (root_id, rel_path, parent_id, name, dir_mtime)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(root_id, rel_path) DO UPDATE SET dir_mtime = excluded.dir_mtime",
            params![root_id, rel_dir, parent_id, name, disk_mtime],
        )?;
        let id: i64 = conn.query_row(
            "SELECT id FROM folders WHERE root_id = ?1 AND rel_path = ?2",
            params![root_id, rel_dir],
            |r| r.get(0),
        )?;
        Ok(id)
    })?;
    folder_id_by_rel.insert(rel_dir.to_string(), fid);
    Ok(fid)
}

/// Ingests an already-walked root into SQLite in resumable chunks of 1,000 files.
/// When the walk succeeded with zero I/O errors while online, removes files independently verified
/// deleted from disk (never deleting anything if the NAS went offline).
pub fn ingest_walked_root_into_db<F>(
    db: &Database,
    root_id: i64,
    root_path: &Path,
    walked: &WalkedRoot,
    mut on_chunk_progress: F,
) -> AppResult<(ScanSummary, Vec<i64>)>
where
    F: FnMut(usize, usize),
{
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

    let mut cxf_stems: HashSet<(PathBuf, String)> = HashSet::with_capacity(walked.cxf_files.len());
    for cxf in &walked.cxf_files {
        if let (Some(parent), Some(stem)) = (cxf.parent(), cxf.file_stem()) {
            cxf_stems.insert((parent.to_path_buf(), normalize_key(&stem.to_string_lossy())));
        }
    }

    let folder_id_by_rel: HashMap<String, i64> = db.with_conn(|conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut map: HashMap<String, i64> = HashMap::with_capacity(walked.dirs.len());

        let mut upsert_stmt = tx.prepare(
            "INSERT INTO folders (root_id, rel_path, parent_id, name, dir_mtime)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(root_id, rel_path) DO UPDATE SET
                parent_id = excluded.parent_id,
                name = excluded.name,
                dir_mtime = excluded.dir_mtime",
        )?;
        let mut lookup_stmt =
            tx.prepare("SELECT id FROM folders WHERE root_id = ?1 AND rel_path = ?2")?;

        for d in &walked.dirs {
            let parent_rel = if d.rel_path.is_empty() {
                None
            } else if let Some((p, _)) = d.rel_path.rsplit_once('/') {
                Some(p.to_string())
            } else {
                Some(String::new())
            };
            let parent_id = parent_rel.and_then(|p| map.get(&p).copied());
            upsert_stmt.execute(params![root_id, d.rel_path, parent_id, d.name, d.mtime])?;
            let fid: i64 = lookup_stmt.query_row(params![root_id, d.rel_path], |r| r.get(0))?;
            map.insert(d.rel_path.clone(), fid);
        }

        drop(upsert_stmt);
        drop(lookup_stmt);
        tx.commit()?;
        Ok(map)
    })?;

    let mut summary = ScanSummary {
        roots_scanned: 1,
        total_seen: walked.media_files.len(),
        folders_checked: walked.dirs.len(),
        folders_changed: walked.dirs.len(),
        io_errors: walked.io_errors.clone(),
        ..Default::default()
    };

    const CHUNK_SIZE: usize = 1000;
    let total = walked.media_files.len();
    let mut seen_rel_paths: HashSet<&str> = HashSet::with_capacity(total);

    for (chunk_idx, chunk) in walked.media_files.chunks(CHUNK_SIZE).enumerate() {
        db.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mut clear_missing_stmt = tx.prepare(
                "UPDATE media_items SET missing_on_disk = 0 WHERE id = ?1 AND missing_on_disk != 0",
            )?;
            let mut update_stmt = tx.prepare(
                "UPDATE media_items
                 SET file_size = ?1, file_mtime = ?2, thumb_status = 'pending', missing_on_disk = 0,
                     width = NULL, height = NULL
                 WHERE id = ?3",
            )?;
            let mut insert_stmt = tx.prepare(
                "INSERT INTO media_items (
                    root_id, folder_id, rel_path, filename, media_type,
                    file_size, file_mtime, taken_at, exif_orientation, caption, thumb_status, missing_on_disk
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, '', 'pending', 0)",
            )?;

            for f in chunk {
                seen_rel_paths.insert(f.rel_posix.as_str());

                let mut mtype = f.media_type.as_str();
                if mtype == "photo" {
                    if let (Some(parent), Some(stem)) = (f.abs_path.parent(), f.abs_path.file_stem()) {
                        if cxf_stems.contains(&(parent.to_path_buf(), normalize_key(&stem.to_string_lossy()))) {
                            mtype = "collage";
                        }
                    }
                }

                if let Some(&(existing_id, old_size, old_mtime)) = existing.get(&f.rel_posix) {
                    if old_size == f.file_size && old_mtime == f.file_mtime {
                        clear_missing_stmt.execute(params![existing_id])?;
                        summary.skipped_unchanged += 1;
                    } else {
                        update_stmt.execute(params![f.file_size, f.file_mtime, existing_id])?;
                        summary.updated_files += 1;
                    }
                    continue;
                }

                let folder_id = *folder_id_by_rel
                    .get(&f.rel_dir)
                    .or_else(|| folder_id_by_rel.get(""))
                    .ok_or_else(|| AppError::NotFound(format!("Ordner {}", f.rel_dir)))?;
                let filename = f
                    .abs_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let fallback_date = format_mtime_local(f.file_mtime);

                insert_stmt.execute(params![
                    root_id,
                    folder_id,
                    f.rel_posix,
                    filename,
                    mtype,
                    f.file_size,
                    f.file_mtime,
                    fallback_date,
                ])?;
                summary.new_files += 1;
            }

            drop(clear_missing_stmt);
            drop(update_stmt);
            drop(insert_stmt);
            tx.commit()?;
            Ok(())
        })?;

        let done = ((chunk_idx + 1) * CHUNK_SIZE).min(total);
        on_chunk_progress(done, total);
    }

    let mut removed_media_ids = Vec::new();
    if walked.io_errors.is_empty() && !seen_rel_paths.is_empty() && is_root_online(root_path) {
        db.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mut del_stmt = tx.prepare("DELETE FROM media_items WHERE id = ?1")?;
            for (rel_path, &(mid, _, _)) in &existing {
                if !seen_rel_paths.contains(rel_path.as_str()) {
                    let abs_file = root_path.join(rel_path);
                    if !abs_file.exists() && is_root_online(root_path) {
                        del_stmt.execute(params![mid])?;
                        removed_media_ids.push(mid);
                        summary.removed_files += 1;
                    }
                }
            }
            drop(del_stmt);

            // Also prune vanished non-root folders that no longer exist on disk
            let db_folders: Vec<(i64, String)> = {
                let mut fstmt = tx.prepare(
                    "SELECT id, rel_path FROM folders WHERE root_id = ?1 AND rel_path != ''",
                )?;
                let list = fstmt
                    .query_map(params![root_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<Vec<(i64, String)>, _>>()?;
                list
            };
            let walked_dir_set: HashSet<&str> =
                walked.dirs.iter().map(|d| d.rel_path.as_str()).collect();
            for (fid, f_rel) in db_folders {
                if !walked_dir_set.contains(f_rel.as_str())
                    && !root_path.join(&f_rel).exists()
                    && is_root_online(root_path)
                {
                    tx.execute("DELETE FROM folders WHERE id = ?1", params![fid])?;
                }
            }

            tx.commit()?;
            Ok(())
        })?;
    }

    db.mark_root_scanned(root_id)?;
    Ok((summary, removed_media_ids))
}

/// Deep full scan of a single root (checks every file's size/mtime).
pub fn scan_root_into_db(db: &Database, root_id: i64, root_path: &Path) -> AppResult<ScanSummary> {
    let walked = walk_root_resilient(root_path, |_, _, _| {})?;
    let (summary, _) = ingest_walked_root_into_db(db, root_id, root_path, &walked, |_, _| {})?;
    Ok(summary)
}

/// Fast incremental scan across all roots using `dir_mtime` skipping (~1-5s for 90k photos).
pub fn scan_all_roots_fast(
    db: &Database,
    only_hot_folders: bool,
    cancel: Option<&AtomicBool>,
) -> AppResult<ScanOutcome> {
    let roots = db.list_roots()?;
    let mut out = ScanOutcome::default();
    for root in roots {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            out.summary.cancelled = true;
            break;
        }
        let p = PathBuf::from(&root.path);
        match scan_root_fast(db, root.id, &p, only_hot_folders, cancel) {
            Ok(part) => {
                out.summary.roots_scanned += part.summary.roots_scanned;
                out.summary.new_files += part.summary.new_files;
                out.summary.updated_files += part.summary.updated_files;
                out.summary.removed_files += part.summary.removed_files;
                out.summary.skipped_unchanged += part.summary.skipped_unchanged;
                out.summary.folders_checked += part.summary.folders_checked;
                out.summary.folders_changed += part.summary.folders_changed;
                out.summary.total_seen += part.summary.total_seen;
                out.summary.io_errors.extend(part.summary.io_errors);
                out.summary.cancelled |= part.summary.cancelled;
                out.new_media_ids.extend(part.new_media_ids);
                out.removed_media_ids.extend(part.removed_media_ids);
            }
            Err(AppError::RootOffline(_)) => {
                out.summary.roots_offline.push(root.path);
            }
            Err(AppError::Cancelled) => {
                out.summary.cancelled = true;
                break;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// Deep verification scan across all roots (optional button inside Settings).
pub fn scan_all_roots_deep(
    db: &Database,
    cancel: Option<&AtomicBool>,
) -> AppResult<ScanOutcome> {
    let roots = db.list_roots()?;
    let mut out = ScanOutcome::default();
    for root in roots {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            out.summary.cancelled = true;
            break;
        }
        let p = PathBuf::from(&root.path);
        match walk_root_resilient_cancellable(&p, cancel, &mut |_, _, _| {}) {
            Ok(walked) => {
                let (part, removed) =
                    ingest_walked_root_into_db(db, root.id, &p, &walked, |_, _| {})?;
                out.summary.roots_scanned += part.roots_scanned;
                out.summary.new_files += part.new_files;
                out.summary.updated_files += part.updated_files;
                out.summary.removed_files += part.removed_files;
                out.summary.skipped_unchanged += part.skipped_unchanged;
                out.summary.folders_checked += part.folders_checked;
                out.summary.folders_changed += part.folders_changed;
                out.summary.total_seen += part.total_seen;
                out.summary.io_errors.extend(part.io_errors);
                out.removed_media_ids.extend(removed);
            }
            Err(AppError::RootOffline(_)) => {
                out.summary.roots_offline.push(root.path);
            }
            Err(AppError::Cancelled) => {
                out.summary.cancelled = true;
                break;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

pub fn scan_all_roots(db: &Database) -> AppResult<ScanSummary> {
    Ok(scan_all_roots_fast(db, false, None)?.summary)
}

fn dir_mtime_secs(path: &Path) -> i64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
