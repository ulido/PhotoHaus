use crate::db::{is_root_online, Database};
use crate::error::{AppError, AppResult};
use crate::picasa::normalize_key;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub roots_scanned: usize,
    pub roots_offline: Vec<String>,
    pub new_files: usize,
    pub updated_files: usize,
    pub skipped_unchanged: usize,
    pub total_seen: usize,
    pub io_errors: Vec<String>,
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

/// Reads EXIF orientation, capture date, and ImageDescription from a photo file.
/// Called lazily when opening a file for thumbnailing or exporting (NEVER during SMB directory walk!)
/// so scanning 90,000 photos over SMB avoids 90,000 sequential file opens.
pub fn read_exif_metadata(path: &Path) -> ExifExtract {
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

/// Reads a directory with brief retry backoff to survive transient SMB / Wi-Fi hiccups.
fn read_dir_with_retry(dir: &Path) -> std::io::Result<Vec<std::fs::DirEntry>> {
    let mut last_err = None;
    for attempt in 0..3 {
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
            std::thread::sleep(Duration::from_millis(400 * (attempt as u64 + 1)));
        }
    }
    Err(last_err.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::Other, "Ordner nicht lesbar")
    }))
}

/// Performs a single-pass, SMB-friendly breadth-first walk of `root_path`.
/// - Captures folders, media files (with size+mtime), `.picasa.ini`, and `.cxf` in ONE pass.
/// - Retries transient SMB `read_dir` glitches up to 3 times.
/// - Aborts immediately with `AppError::RootOffline` if the NAS mount drops mid-walk,
///   instead of silently producing partial/empty albums!
pub fn walk_root_resilient<F>(root_path: &Path, mut on_progress: F) -> AppResult<WalkedRoot>
where
    F: FnMut(usize, usize, &str), // (dirs_seen, files_seen, current_rel_dir)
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

    // Queue holds `(abs_dir, rel_posix_dir)`
    let mut queue: VecDeque<(PathBuf, String)> = VecDeque::new();
    queue.push_back((root_path.to_path_buf(), String::new()));

    let mut consecutive_io_errors = 0usize;
    let mut last_reported_files = 0usize;

    while let Some((dir_path, rel_dir)) = queue.pop_front() {
        let entries = match read_dir_with_retry(&dir_path) {
            Ok(e) => {
                consecutive_io_errors = 0;
                e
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
                // If root itself became unreachable or 5 consecutive directories failed,
                // the SMB network connection dropped — abort clearly so user knows to retry!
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
            // Never follow symlinks (avoids loops and escaping NAS root)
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

/// Ingests an already-walked root into SQLite in resumable chunks of 1,000 files.
/// Zero SMB file opens happen here — EXIF is extracted lazily by the background thumbnail worker.
pub fn ingest_walked_root_into_db<F>(
    db: &Database,
    root_id: i64,
    walked: &WalkedRoot,
    mut on_chunk_progress: F,
) -> AppResult<ScanSummary>
where
    F: FnMut(usize, usize), // (processed, total)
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

    // Map sibling `.cxf` files by `(parent_dir, normalized_stem)` to classify collage JPEGs
    let mut cxf_stems: HashSet<(PathBuf, String)> = HashSet::with_capacity(walked.cxf_files.len());
    for cxf in &walked.cxf_files {
        if let (Some(parent), Some(stem)) = (cxf.parent(), cxf.file_stem()) {
            cxf_stems.insert((parent.to_path_buf(), normalize_key(&stem.to_string_lossy())));
        }
    }

    // 1. Upsert all folders (BFS order guarantees parent always precedes children)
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
        io_errors: walked.io_errors.clone(),
        ..Default::default()
    };

    // 2. Upsert media items in chunks of 1,000 so large 90k libraries commit incrementally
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
                let fallback_date = DateTime::<Utc>::from_timestamp(f.file_mtime, 0)
                    .map(|dt| dt.format("%Y-%m-%dT%H:%M:%S").to_string());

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

    // 3. Only flag missing_on_disk if the walk succeeded with ZERO I/O errors
    if walked.io_errors.is_empty() && !seen_rel_paths.is_empty() {
        db.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            for (rel_path, &(mid, _, _)) in &existing {
                if !seen_rel_paths.contains(rel_path.as_str()) {
                    let cur: Option<i32> = tx
                        .query_row(
                            "SELECT missing_on_disk FROM media_items WHERE id = ?1",
                            params![mid],
                            |r| r.get(0),
                        )
                        .optional()?;
                    if cur == Some(0) {
                        tx.execute(
                            "UPDATE media_items SET missing_on_disk = 1 WHERE id = ?1",
                            params![mid],
                        )?;
                    }
                }
            }
            tx.commit()?;
            Ok(())
        })?;
    }

    db.mark_root_scanned(root_id)?;
    Ok(summary)
}

/// Scans a single library root incrementally and strictly read-only.
pub fn scan_root_into_db(db: &Database, root_id: i64, root_path: &Path) -> AppResult<ScanSummary> {
    let walked = walk_root_resilient(root_path, |_, _, _| {})?;
    ingest_walked_root_into_db(db, root_id, &walked, |_, _| {})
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
                total.io_errors.extend(part.io_errors);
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
