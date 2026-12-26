use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::media::scanner::{ingest_walked_root_into_db, walk_root_resilient, WalkedRoot};
use crate::picasa::cxf_parser::{parse_cxf_file, ParsedCxf};
use crate::picasa::ini_parser::parse_picasa_ini_file;
use crate::picasa::pal_parser::parse_pal_file;
use crate::picasa::pmp_parser::parse_db3_dir;
use crate::picasa::{normalize_key, PicasaAlbumMeta};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PicasaImportPreview {
    pub photo_count: usize,
    pub video_count: usize,
    pub collage_count: usize,
    pub ini_files_found: usize,
    pub pal_files_found: usize,
    pub db3_found: bool,
    pub albums_found: usize,
    pub captions_found: usize,
    pub rotations_found: usize,
    pub matched_album_entries: usize,
    pub unmatched_album_entries: usize,
    pub sample_album_names: Vec<String>,
    pub sample_unmatched: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PicasaImportReport {
    pub photos_imported: usize,
    pub videos_imported: usize,
    pub collages_imported: usize,
    pub albums_imported: usize,
    pub album_links_created: usize,
    pub captions_applied: usize,
    pub rotations_applied: usize,
    pub unmatched_entries: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportProgressEvent {
    pub phase: String,
    pub current: usize,
    pub total: usize,
    pub detail: String,
}

#[derive(Debug, Clone)]
struct DiscoveredFile {
    root_idx: usize,
    rel_path_key: String,
    filename_key: String,
    media_type: String,
    cxf_info: Option<ParsedCxf>,
}

struct CollectedPicasaData {
    walked_roots: Vec<WalkedRoot>,
    files: Vec<DiscoveredFile>,
    albums: HashMap<String, PicasaAlbumMeta>,
    ini_file_meta: HashMap<(usize, String), crate::picasa::PicasaFileMeta>,
    db3_captions: HashMap<String, String>,
    ini_files_found: usize,
    pal_files_found: usize,
    db3_found: bool,
    warnings: Vec<String>,
}

/// Single-pass resilient collector: walks each NAS root ONCE, capturing directories,
/// media files, `.picasa.ini`, and `.cxf` files while emitting live progress.
fn collect_picasa_data<F>(
    photo_roots: &[PathBuf],
    picasa_appdata_dir: Option<&Path>,
    on_progress: &mut F,
) -> AppResult<CollectedPicasaData>
where
    F: FnMut(ImportProgressEvent),
{
    if photo_roots.is_empty() {
        return Err(AppError::InvalidInput(
            "Bitte mindestens einen Foto-Ordner auswählen".into(),
        ));
    }

    let mut walked_roots = Vec::with_capacity(photo_roots.len());
    let mut files = Vec::new();
    let mut albums: HashMap<String, PicasaAlbumMeta> = HashMap::new();
    let mut ini_file_meta: HashMap<(usize, String), crate::picasa::PicasaFileMeta> = HashMap::new();
    let mut ini_files_found = 0usize;
    let mut warnings = Vec::new();

    for (root_idx, root) in photo_roots.iter().enumerate() {
        on_progress(ImportProgressEvent {
            phase: "walk".into(),
            current: root_idx,
            total: photo_roots.len(),
            detail: format!("Durchsuche {}...", root.display()),
        });

        let walked = walk_root_resilient(root, |dirs_seen, files_seen, cur_dir| {
            let folder_hint = if cur_dir.is_empty() {
                root.file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default()
            } else {
                cur_dir.to_string()
            };
            on_progress(ImportProgressEvent {
                phase: "walk".into(),
                current: files_seen,
                total: 0,
                detail: format!(
                    "{files_seen} Dateien in {dirs_seen} Ordnern gefunden ({folder_hint})"
                ),
            });
        })?;

        for io_err in &walked.io_errors {
            warnings.push(format!("Ordner nicht lesbar: {io_err}"));
        }

        // Parse .cxf files discovered during the single walk
        let mut cxf_by_dir_stem: HashMap<(PathBuf, String), ParsedCxf> =
            HashMap::with_capacity(walked.cxf_files.len());
        for cxf_path in &walked.cxf_files {
            if let (Some(parent), Some(stem)) = (cxf_path.parent(), cxf_path.file_stem()) {
                match parse_cxf_file(cxf_path) {
                    Ok(parsed) => {
                        let stem_key = normalize_key(&stem.to_string_lossy());
                        cxf_by_dir_stem.insert((parent.to_path_buf(), stem_key), parsed);
                    }
                    Err(e) => warnings.push(format!("CXF {}: {e}", cxf_path.display())),
                }
            }
        }

        // Parse .picasa.ini files discovered during the single walk
        let ini_total = walked.ini_files.len();
        for (idx, ini_path) in walked.ini_files.iter().enumerate() {
            ini_files_found += 1;
            if idx % 25 == 0 || idx + 1 == ini_total {
                on_progress(ImportProgressEvent {
                    phase: "ini".into(),
                    current: idx + 1,
                    total: ini_total,
                    detail: format!(
                        "Lese Picasa-Einstellungen (.picasa.ini): {} / {ini_total}",
                        idx + 1
                    ),
                });
            }
            let parent_dir = ini_path.parent().unwrap_or(root);
            let rel_dir = parent_dir
                .strip_prefix(root)
                .ok()
                .map(|r| {
                    r.components()
                        .map(|c| c.as_os_str().to_string_lossy().to_string())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .unwrap_or_default();

            match parse_picasa_ini_file(ini_path) {
                Ok(parsed) => {
                    for (uid, alb) in parsed.albums {
                        merge_album(&mut albums, uid, alb);
                    }
                    for (fname_key, fmeta) in parsed.files {
                        let rel_key = if rel_dir.is_empty() {
                            fname_key
                        } else {
                            format!("{}/{}", normalize_key(&rel_dir), fname_key)
                        };
                        ini_file_meta.insert((root_idx, rel_key), fmeta);
                    }
                }
                Err(e) => warnings.push(format!("INI {}: {e}", ini_path.display())),
            }
        }

        // Pair media files with sibling .cxf collage metadata
        for f in &walked.media_files {
            let mut mtype = f.media_type.clone();
            let mut cxf_info = None;
            if mtype == "photo" {
                if let (Some(parent), Some(stem)) = (f.abs_path.parent(), f.abs_path.file_stem()) {
                    let stem_key = normalize_key(&stem.to_string_lossy());
                    if let Some(cxf) = cxf_by_dir_stem.get(&(parent.to_path_buf(), stem_key)) {
                        mtype = "collage".to_string();
                        cxf_info = Some(cxf.clone());

                        if let Some(uid) = &cxf.album_uid {
                            let alb = PicasaAlbumMeta {
                                uid: uid.clone(),
                                name: cxf.album_title.clone().unwrap_or_else(|| "Collagen".into()),
                                description: String::new(),
                                album_date: cxf.album_date_iso.clone(),
                                album_date_display: cxf.album_date_display.clone(),
                                ordered_files: vec![],
                            };
                            merge_album(&mut albums, uid.clone(), alb);
                        }
                    }
                }
            }
            let filename_key = f
                .abs_path
                .file_name()
                .map(|n| normalize_key(&n.to_string_lossy()))
                .unwrap_or_default();
            let rel_path_key = normalize_key(&f.rel_posix);

            files.push(DiscoveredFile {
                root_idx,
                rel_path_key,
                filename_key,
                media_type: mtype,
                cxf_info,
            });
        }

        walked_roots.push(walked);
    }

    // 2. Scan optional Picasa AppData folder for .pal album files and db3/
    let mut pal_files_found = 0usize;
    let mut db3_found = false;
    let mut db3_captions = HashMap::new();

    if let Some(appdata) = picasa_appdata_dir {
        if appdata.exists() && appdata.is_dir() {
            on_progress(ImportProgressEvent {
                phase: "appdata".into(),
                current: 0,
                total: 1,
                detail: "Lese Picasa-Alben (.pal) und Datenbank (db3)...".into(),
            });

            for entry in WalkDir::new(appdata).follow_links(false).into_iter().flatten() {
                let path = entry.path();
                if entry.file_type().is_dir()
                    && entry.file_name().to_string_lossy().eq_ignore_ascii_case("db3")
                {
                    db3_found = true;
                    let parsed_db3 = parse_db3_dir(path);
                    warnings.extend(parsed_db3.warnings);
                    for (uid, alb) in parsed_db3.albums {
                        merge_album(&mut albums, uid, alb);
                    }
                    for (fname, cap) in parsed_db3.captions_by_filename {
                        db3_captions.entry(fname).or_insert(cap);
                    }
                } else if entry.file_type().is_file() {
                    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                        if ext.eq_ignore_ascii_case("pal") {
                            pal_files_found += 1;
                            match parse_pal_file(path) {
                                Ok(alb) => {
                                    if !alb.uid.is_empty() {
                                        let uid = alb.uid.clone();
                                        merge_album(&mut albums, uid, alb);
                                    }
                                }
                                Err(e) => warnings.push(format!("PAL {}: {e}", path.display())),
                            }
                        }
                    }
                }
            }

            if !db3_found && appdata.join("albumdata_uid.pmp").exists() {
                db3_found = true;
                let parsed_db3 = parse_db3_dir(appdata);
                warnings.extend(parsed_db3.warnings);
                for (uid, alb) in parsed_db3.albums {
                    merge_album(&mut albums, uid, alb);
                }
                for (fname, cap) in parsed_db3.captions_by_filename {
                    db3_captions.entry(fname).or_insert(cap);
                }
            }
        }
    }

    Ok(CollectedPicasaData {
        walked_roots,
        files,
        albums,
        ini_file_meta,
        db3_captions,
        ini_files_found,
        pal_files_found,
        db3_found,
        warnings,
    })
}

fn merge_album(map: &mut HashMap<String, PicasaAlbumMeta>, uid: String, incoming: PicasaAlbumMeta) {
    let entry = map.entry(uid.clone()).or_insert_with(|| PicasaAlbumMeta {
        uid,
        ..Default::default()
    });
    if entry.name.is_empty() && !incoming.name.is_empty() {
        entry.name = incoming.name;
    }
    if entry.description.is_empty() && !incoming.description.is_empty() {
        entry.description = incoming.description;
    }
    if entry.album_date.is_none() && incoming.album_date.is_some() {
        entry.album_date = incoming.album_date;
    }
    if entry.album_date_display.is_none() && incoming.album_date_display.is_some() {
        entry.album_date_display = incoming.album_date_display;
    }
    if entry.ordered_files.is_empty() && !incoming.ordered_files.is_empty() {
        entry.ordered_files = incoming.ordered_files;
    }
}

struct PathResolver {
    by_rel: HashMap<String, Vec<usize>>,
    by_suffix2: HashMap<String, Vec<usize>>,
    by_filename: HashMap<String, Vec<usize>>,
}

impl PathResolver {
    fn build(files: &[DiscoveredFile]) -> Self {
        let mut by_rel: HashMap<String, Vec<usize>> = HashMap::with_capacity(files.len());
        let mut by_suffix2: HashMap<String, Vec<usize>> = HashMap::with_capacity(files.len());
        let mut by_filename: HashMap<String, Vec<usize>> = HashMap::with_capacity(files.len());

        for (idx, f) in files.iter().enumerate() {
            by_rel.entry(f.rel_path_key.clone()).or_default().push(idx);
            by_filename
                .entry(f.filename_key.clone())
                .or_default()
                .push(idx);

            let parts: Vec<&str> = f.rel_path_key.split('/').collect();
            if parts.len() >= 2 {
                let s2 = format!("{}/{}", parts[parts.len() - 2], parts[parts.len() - 1]);
                by_suffix2.entry(s2).or_default().push(idx);
            }
        }

        Self {
            by_rel,
            by_suffix2,
            by_filename,
        }
    }

    fn resolve(&self, normalized_picasa_path: &str) -> Option<usize> {
        let key = normalize_key(normalized_picasa_path);
        if let Some(list) = self.by_rel.get(&key) {
            if let Some(&first) = list.first() {
                return Some(first);
            }
        }

        let parts: Vec<&str> = key.split('/').filter(|p| !p.is_empty()).collect();
        for start in 1..parts.len() {
            let suffix = parts[start..].join("/");
            if let Some(list) = self.by_rel.get(&suffix) {
                if let Some(&first) = list.first() {
                    return Some(first);
                }
            }
        }

        if parts.len() >= 2 {
            let s2 = format!("{}/{}", parts[parts.len() - 2], parts[parts.len() - 1]);
            if let Some(list) = self.by_suffix2.get(&s2) {
                if list.len() == 1 {
                    return Some(list[0]);
                }
            }
        }

        if let Some(&fname) = parts.last() {
            if let Some(list) = self.by_filename.get(fname) {
                if list.len() == 1 {
                    return Some(list[0]);
                }
            }
        }

        None
    }
}

pub fn preview_picasa_import(
    photo_roots: &[PathBuf],
    picasa_appdata_dir: Option<&Path>,
) -> AppResult<PicasaImportPreview> {
    preview_picasa_import_with_progress(photo_roots, picasa_appdata_dir, |_| {})
}

pub fn preview_picasa_import_with_progress<F>(
    photo_roots: &[PathBuf],
    picasa_appdata_dir: Option<&Path>,
    mut on_progress: F,
) -> AppResult<PicasaImportPreview>
where
    F: FnMut(ImportProgressEvent),
{
    let data = collect_picasa_data(photo_roots, picasa_appdata_dir, &mut on_progress)?;
    let resolver = PathResolver::build(&data.files);

    let photo_count = data.files.iter().filter(|f| f.media_type == "photo").count();
    let video_count = data.files.iter().filter(|f| f.media_type == "video").count();
    let collage_count = data
        .files
        .iter()
        .filter(|f| f.media_type == "collage")
        .count();

    let mut matched_album_entries = 0usize;
    let mut unmatched_album_entries = 0usize;
    let mut sample_unmatched = Vec::new();

    for alb in data.albums.values() {
        for raw_path in &alb.ordered_files {
            if resolver.resolve(raw_path).is_some() {
                matched_album_entries += 1;
            } else {
                unmatched_album_entries += 1;
                if sample_unmatched.len() < 8 {
                    sample_unmatched.push(raw_path.clone());
                }
            }
        }
    }

    for fmeta in data.ini_file_meta.values() {
        matched_album_entries += fmeta.albums.len();
    }
    for f in &data.files {
        if f.cxf_info.as_ref().and_then(|c| c.album_uid.as_ref()).is_some() {
            matched_album_entries += 1;
        }
    }

    let captions_found = data
        .ini_file_meta
        .values()
        .filter(|m| m.caption.is_some())
        .count()
        + data.db3_captions.len();
    let rotations_found = data
        .ini_file_meta
        .values()
        .filter(|m| m.rotation.unwrap_or(0) != 0)
        .count();

    let mut album_names: Vec<String> = data
        .albums
        .values()
        .filter(|a| !a.name.is_empty())
        .map(|a| a.name.clone())
        .collect();
    album_names.sort();
    album_names.truncate(12);

    Ok(PicasaImportPreview {
        photo_count,
        video_count,
        collage_count,
        ini_files_found: data.ini_files_found,
        pal_files_found: data.pal_files_found,
        db3_found: data.db3_found,
        albums_found: data.albums.len(),
        captions_found,
        rotations_found,
        matched_album_entries,
        unmatched_album_entries,
        sample_album_names: album_names,
        sample_unmatched,
        warnings: data.warnings,
    })
}

pub fn run_picasa_import<F>(
    db: &Database,
    photo_roots: &[PathBuf],
    picasa_appdata_dir: Option<&Path>,
    mut on_progress: F,
) -> AppResult<PicasaImportReport>
where
    F: FnMut(ImportProgressEvent),
{
    // Phase 1: Single-pass resilient SMB walk + Picasa metadata parsing
    let data = collect_picasa_data(photo_roots, picasa_appdata_dir, &mut on_progress)?;
    let resolver = PathResolver::build(&data.files);

    // Phase 2: Ingest already-walked roots into SQLite in resumable chunks (ZERO second SMB walk!)
    let mut root_ids = Vec::with_capacity(photo_roots.len());
    for (idx, (root_path, walked)) in photo_roots
        .iter()
        .zip(data.walked_roots.iter())
        .enumerate()
    {
        let root = db.add_or_get_root(root_path, None)?;
        let root_label = root_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("Ordner {}", idx + 1));

        ingest_walked_root_into_db(db, root.id, root_path, walked, |done, total| {
            on_progress(ImportProgressEvent {
                phase: "ingest".into(),
                current: done,
                total,
                detail: format!("Speichere Dateien aus {root_label}: {done} / {total}"),
            });
        })?;
        root_ids.push(root.id);
    }

    // Build lookup from `(root_idx, rel_path_key)` -> `media_id`
    let mut media_id_map: HashMap<(usize, String), i64> = HashMap::with_capacity(data.files.len());
    db.with_conn(|conn| {
        for (root_idx, &root_id) in root_ids.iter().enumerate() {
            let mut stmt =
                conn.prepare("SELECT id, rel_path FROM media_items WHERE root_id = ?1")?;
            let rows = stmt.query_map(params![root_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows.flatten() {
                media_id_map.insert((root_idx, normalize_key(&row.1)), row.0);
            }
        }
        Ok(())
    })?;

    on_progress(ImportProgressEvent {
        phase: "metadata".into(),
        current: 0,
        total: data.albums.len(),
        detail: "Übernehme Bildbeschreibungen, Drehungen, Collagen und Alben...".into(),
    });

    let mut captions_applied = 0usize;
    let mut rotations_applied = 0usize;
    let mut collages_imported = 0usize;
    let mut albums_imported = 0usize;
    let mut album_links_created = 0usize;
    let mut unmatched_entries = 0usize;

    let now = Utc::now().to_rfc3339();

    db.with_conn(|conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

        // 1. Apply per-file Picasa metadata
        for f in &data.files {
            let Some(&media_id) = media_id_map.get(&(f.root_idx, f.rel_path_key.clone())) else {
                continue;
            };

            if f.media_type == "collage" {
                collages_imported += 1;
                let source_json = f
                    .cxf_info
                    .as_ref()
                    .and_then(|c| serde_json::to_string(c).ok());
                let cxf_date = f
                    .cxf_info
                    .as_ref()
                    .and_then(|c| c.album_date_iso.as_deref());
                tx.execute(
                    "UPDATE media_items
                     SET media_type = 'collage',
                         collage_source_json = COALESCE(?1, collage_source_json),
                         taken_at = CASE WHEN date_source = 'mtime' AND ?2 IS NOT NULL THEN ?2 ELSE taken_at END,
                         date_source = CASE WHEN date_source = 'mtime' AND ?2 IS NOT NULL THEN 'cxf' ELSE date_source END
                     WHERE id = ?3",
                    params![source_json, cxf_date, media_id],
                )?;
            }

            if let Some(fmeta) = data.ini_file_meta.get(&(f.root_idx, f.rel_path_key.clone())) {
                if let Some(rot) = fmeta.rotation {
                    if rot != 0 {
                        tx.execute(
                            "UPDATE media_items SET user_rotation = ?1, thumb_status = 'pending' WHERE id = ?2",
                            params![rot, media_id],
                        )?;
                        rotations_applied += 1;
                    }
                }
                if let Some(cap) = &fmeta.caption {
                    tx.execute(
                        "UPDATE media_items SET caption = ?1 WHERE id = ?2 AND (caption = '' OR caption IS NULL)",
                        params![cap, media_id],
                    )?;
                    captions_applied += 1;
                }
                if let Some(uid) = &fmeta.picasa_uid {
                    tx.execute(
                        "UPDATE media_items SET picasa_uid = ?1 WHERE id = ?2",
                        params![uid, media_id],
                    )?;
                }
                if !fmeta.text_overlays.is_empty() {
                    if let Ok(text_json) = serde_json::to_string(&fmeta.text_overlays) {
                        tx.execute(
                            "UPDATE media_items SET picasa_text_json = ?1 WHERE id = ?2",
                            params![text_json, media_id],
                        )?;
                    }
                }
            }

            if let Some(cap) = data.db3_captions.get(&f.filename_key) {
                let updated = tx.execute(
                    "UPDATE media_items SET caption = ?1 WHERE id = ?2 AND (caption = '' OR caption IS NULL)",
                    params![cap, media_id],
                )?;
                if updated > 0 {
                    captions_applied += 1;
                }
            }
        }

        // 2 & 3. Resolve matched items for each Picasa album FIRST, and only create/update
        //        albums that actually have >= 1 matched item (prevents db3 / stale .picasa.ini ghost albums).
        for (uid, alb) in &data.albums {
            let mut ordered_media_ids: Vec<i64> = Vec::new();
            let mut seen: HashSet<i64> = HashSet::new();

            // A: .pal explicit order
            for raw_path in &alb.ordered_files {
                if let Some(fidx) = resolver.resolve(raw_path) {
                    let df = &data.files[fidx];
                    if let Some(&mid) = media_id_map.get(&(df.root_idx, df.rel_path_key.clone())) {
                        if seen.insert(mid) {
                            ordered_media_ids.push(mid);
                        }
                    }
                } else {
                    unmatched_entries += 1;
                }
            }

            // B: .picasa.ini membership
            let mut ini_extras: Vec<(String, i64)> = Vec::new();
            for ((r_idx, r_key), fmeta) in &data.ini_file_meta {
                if fmeta.albums.iter().any(|a| a == uid) {
                    if let Some(&mid) = media_id_map.get(&(*r_idx, r_key.clone())) {
                        if !seen.contains(&mid) {
                            ini_extras.push((r_key.clone(), mid));
                        }
                    }
                }
            }
            ini_extras.sort_by(|a, b| natord::compare(&a.0, &b.0));
            for (_, mid) in ini_extras {
                if seen.insert(mid) {
                    ordered_media_ids.push(mid);
                }
            }

            // C: .cxf collages belonging to this albumUID
            let mut cxf_extras: Vec<(String, i64)> = Vec::new();
            for f in &data.files {
                if let Some(cxf) = &f.cxf_info {
                    if cxf.album_uid.as_deref() == Some(uid.as_str()) {
                        if let Some(&mid) = media_id_map.get(&(f.root_idx, f.rel_path_key.clone())) {
                            if !seen.contains(&mid) {
                                let stem = Path::new(&f.filename_key)
                                    .file_stem()
                                    .map(|s| s.to_string_lossy().to_string())
                                    .unwrap_or_else(|| f.filename_key.clone());
                                cxf_extras.push((stem, mid));
                            }
                        }
                    }
                }
            }
            cxf_extras.sort_by(|a, b| natord::compare(&a.0, &b.0));
            for (_, mid) in cxf_extras {
                if seen.insert(mid) {
                    ordered_media_ids.push(mid);
                }
            }

            // Skip empty ghost entries from db3 / stale .picasa.ini sections
            if ordered_media_ids.is_empty() {
                continue;
            }

            let name = if alb.name.trim().is_empty() {
                format!("Album {}", &uid[..uid.len().min(8)])
            } else {
                alb.name.trim().to_string()
            };

            let existing_id: Option<i64> = tx
                .query_row(
                    "SELECT id FROM albums WHERE picasa_uid = ?1",
                    params![uid],
                    |r| r.get(0),
                )
                .optional()?;

            let album_id = if let Some(id) = existing_id {
                tx.execute(
                    "UPDATE albums SET name = ?1, description = CASE WHEN description = '' THEN ?2 ELSE description END,
                     album_date = COALESCE(album_date, ?3), album_date_display = COALESCE(album_date_display, ?4),
                     updated_at = ?5 WHERE id = ?6",
                    params![name, alb.description, alb.album_date, alb.album_date_display, now, id],
                )?;
                id
            } else {
                tx.execute(
                    "INSERT INTO albums (name, description, album_date, album_date_display, picasa_uid, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![name, alb.description, alb.album_date, alb.album_date_display, uid, now, now],
                )?;
                albums_imported += 1;
                tx.last_insert_rowid()
            };

            tx.execute("DELETE FROM album_items WHERE album_id = ?1", params![album_id])?;
            let mut stmt = tx.prepare(
                "INSERT INTO album_items (album_id, media_id, position, added_at)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (pos, mid) in ordered_media_ids.iter().enumerate() {
                stmt.execute(params![album_id, mid, pos as i64, now])?;
                album_links_created += 1;
            }
        }

        // Clean up any leftover 0-entry ghost Picasa albums from earlier imports
        tx.execute(
            "DELETE FROM albums
             WHERE picasa_uid IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM album_items ai WHERE ai.album_id = albums.id)",
            [],
        )?;

        tx.commit()?;
        Ok(())
    })?;

    let photo_count = data.files.iter().filter(|f| f.media_type == "photo").count();
    let video_count = data.files.iter().filter(|f| f.media_type == "video").count();

    on_progress(ImportProgressEvent {
        phase: "done".into(),
        current: 1,
        total: 1,
        detail: "Import erfolgreich abgeschlossen!".into(),
    });

    Ok(PicasaImportReport {
        photos_imported: photo_count,
        videos_imported: video_count,
        collages_imported,
        albums_imported,
        album_links_created,
        captions_applied,
        rotations_applied,
        unmatched_entries,
        warnings: data.warnings,
    })
}

/// One-time automatic backfill for already-imported libraries: checks catalogued folders
/// for `.picasa.ini` / `picasa.ini` files and populates `media_items.picasa_text_json`
/// without requiring a full re-import (strictly read-only on NAS files).
pub fn backfill_picasa_text_overlays_once(db: &Database) -> AppResult<usize> {
    if db
        .get_setting("migration_backfill_picasa_text_v1")?
        .as_deref()
        == Some("1")
    {
        return Ok(0);
    }

    let roots = db.list_roots()?;
    if roots.is_empty() {
        return Ok(0);
    }

    let mut all_roots_online = true;
    let mut updated_count = 0usize;

    for root in &roots {
        let root_path = PathBuf::from(&root.path);
        if !root.online {
            all_roots_online = false;
            continue;
        }

        let folders: Vec<(i64, String)> = db.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT id, rel_path FROM folders WHERE root_id = ?1")?;
            let list = stmt
                .query_map(params![root.id], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(list)
        })?;

        for (fid, rel_dir) in folders {
            let abs_dir = if rel_dir.is_empty() {
                root_path.clone()
            } else {
                root_path.join(&rel_dir)
            };
            let ini_path = {
                let dot = abs_dir.join(".picasa.ini");
                if dot.exists() {
                    Some(dot)
                } else {
                    let nodot = abs_dir.join("picasa.ini");
                    if nodot.exists() {
                        Some(nodot)
                    } else {
                        None
                    }
                }
            };
            let Some(ini_file) = ini_path else {
                continue;
            };
            let Ok(parsed) = parse_picasa_ini_file(&ini_file) else {
                continue;
            };

            let files_with_text: Vec<(String, String)> = parsed
                .files
                .into_iter()
                .filter(|(_, meta)| !meta.text_overlays.is_empty())
                .filter_map(|(fname_key, meta)| {
                    serde_json::to_string(&meta.text_overlays)
                        .ok()
                        .map(|json| (fname_key, json))
                })
                .collect();

            if files_with_text.is_empty() {
                continue;
            }

            db.with_conn(|conn| {
                let mut f_stmt = conn.prepare(
                    "SELECT id, filename FROM media_items WHERE folder_id = ?1",
                )?;
                let db_items: HashMap<String, i64> = f_stmt
                    .query_map(params![fid], |r| {
                        Ok((normalize_key(&r.get::<_, String>(1)?), r.get::<_, i64>(0)?))
                    })?
                    .flatten()
                    .collect();

                let mut upd = conn.prepare(
                    "UPDATE media_items SET picasa_text_json = ?1 WHERE id = ?2",
                )?;
                for (fname_key, json) in &files_with_text {
                    if let Some(&mid) = db_items.get(fname_key) {
                        upd.execute(params![json, mid])?;
                        updated_count += 1;
                    }
                }
                Ok(())
            })?;
        }
    }

    if all_roots_online {
        db.set_setting("migration_backfill_picasa_text_v1", "1")?;
    }

    Ok(updated_count)
}
