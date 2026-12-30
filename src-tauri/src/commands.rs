use crate::db::albums::AlbumSummary;
use crate::db::backup::BackupInfo;
use crate::db::media::{
    DateRangeResult, FolderNode, LibraryStats, MediaItemDto, SearchResults, TimelineMonthBucket,
};
use crate::db::undo::{UndoResult, UndoState};
use crate::db::{AppSettings, Database, LibraryRoot};
use crate::error::{AppError, AppResult};
use crate::export::{
    estimate_album_export, export_album, list_removable_drives, ExportEstimate, ExportOptions,
    ExportReport, RemovableDrive,
};
use crate::media::scanner::{
    scan_all_roots_deep, scan_all_roots_fast, scan_root_into_db, ScanSummary,
};
use crate::media::thumbnails::ThumbnailService;
use crate::picasa::importer::{
    preview_picasa_import_with_progress, run_picasa_import, PicasaImportPreview, PicasaImportReport,
};
use crate::updater::{check_github_update, install_github_update, UpdateCheckResult};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State, WebviewWindow};

pub struct AppState {
    pub db: Arc<Database>,
    pub thumbs: Arc<ThumbnailService>,
    pub app_data_dir: PathBuf,
    pub export_cancel: Arc<AtomicBool>,
    pub scan_cancel: Arc<AtomicBool>,
    pub scan_running: Arc<AtomicBool>,
    pub shutdown: Arc<AtomicBool>,
    pub backup_dirty: Arc<AtomicBool>,
    pub presentation_active: AtomicBool,
    pub was_fullscreen_before_presentation: AtomicBool,
    pub caffeinate_child: Mutex<Option<Child>>,
}

#[cfg(target_os = "windows")]
mod win_sleep {
    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;

    extern "system" {
        fn SetThreadExecutionState(es_flags: u32) -> u32;
    }

    pub fn prevent_sleep() {
        unsafe {
            let _ = SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
        }
    }

    pub fn allow_sleep() {
        unsafe {
            let _ = SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

impl AppState {
    pub fn mark_backup_dirty(&self) {
        self.backup_dirty.store(true, Ordering::Relaxed);
    }

    pub fn stop_presentation_sleep_guard(&self) {
        if let Ok(mut guard) = self.caffeinate_child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        #[cfg(target_os = "windows")]
        win_sleep::allow_sleep();
        self.presentation_active.store(false, Ordering::SeqCst);
    }

    pub fn effective_backup_dir(&self) -> Option<PathBuf> {
        let settings = self.db.get_settings().ok()?;
        if !settings.backup_enabled {
            return None;
        }
        if let Some(custom) = settings.backup_dir {
            return Some(PathBuf::from(custom));
        }
        // Default to <first_online_root>/_PhotoHaus_Backup
        let roots = self.db.list_roots().ok()?;
        roots
            .into_iter()
            .find(|r| r.online)
            .map(|r| PathBuf::from(r.path).join("_PhotoHaus_Backup"))
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStatus {
    pub roots: Vec<LibraryRoot>,
    pub stats: LibraryStats,
    pub any_offline: bool,
    pub app_version: String,
}

#[tauri::command]
pub fn get_library_status(state: State<'_, AppState>) -> AppResult<LibraryStatus> {
    let roots = state.db.list_roots()?;
    let stats = state.db.get_library_stats()?;
    let any_offline = roots.iter().any(|r| !r.online);
    Ok(LibraryStatus {
        roots,
        stats,
        any_offline,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    })
}

#[tauri::command]
pub async fn add_library_root(
    state: State<'_, AppState>,
    path: String,
    name: Option<String>,
) -> AppResult<ScanSummary> {
    let db = Arc::clone(&state.db);
    let root_path = PathBuf::from(path);
    let summary = tokio::task::spawn_blocking(move || {
        let root = db.add_or_get_root(&root_path, name.as_deref())?;
        scan_root_into_db(&db, root.id, &root_path)
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))??;
    state.mark_backup_dirty();
    Ok(summary)
}

#[tauri::command]
pub fn remove_library_root(state: State<'_, AppState>, root_id: i64) -> AppResult<()> {
    state.db.remove_root(root_id)?;
    state.mark_backup_dirty();
    Ok(())
}

#[tauri::command]
pub async fn scan_library(state: State<'_, AppState>) -> AppResult<ScanSummary> {
    if state
        .scan_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(ScanSummary::default());
    }
    state.scan_cancel.store(false, Ordering::Relaxed);
    let db = Arc::clone(&state.db);
    let thumbs = Arc::clone(&state.thumbs);
    let cancel = Arc::clone(&state.scan_cancel);
    let running = Arc::clone(&state.scan_running);

    let res = tokio::task::spawn_blocking(move || {
        let out = scan_all_roots_fast(&db, false, Some(&cancel));
        running.store(false, Ordering::SeqCst);
        if let Ok(ref outcome) = out {
            if !outcome.new_media_ids.is_empty() {
                thumbs.prioritize(&outcome.new_media_ids);
                thumbs.prioritize_dates(&outcome.new_media_ids);
            }
            for &mid in &outcome.removed_media_ids {
                thumbs.invalidate_thumb(mid);
            }
        }
        out.map(|outcome| outcome.summary)
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))?;
    res
}

#[tauri::command]
pub async fn deep_scan_library(state: State<'_, AppState>) -> AppResult<ScanSummary> {
    if state
        .scan_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(ScanSummary::default());
    }
    state.scan_cancel.store(false, Ordering::Relaxed);
    let db = Arc::clone(&state.db);
    let thumbs = Arc::clone(&state.thumbs);
    let cancel = Arc::clone(&state.scan_cancel);
    let running = Arc::clone(&state.scan_running);

    tokio::task::spawn_blocking(move || {
        let out = scan_all_roots_deep(&db, Some(&cancel));
        running.store(false, Ordering::SeqCst);
        if let Ok(ref outcome) = out {
            for &mid in &outcome.removed_media_ids {
                thumbs.invalidate_thumb(mid);
            }
        }
        out.map(|outcome| outcome.summary)
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))?
}

#[tauri::command]
pub fn cancel_scan(state: State<'_, AppState>) {
    state.scan_cancel.store(true, Ordering::Relaxed);
}

#[tauri::command]
pub async fn preview_picasa(
    app: AppHandle,
    photo_roots: Vec<String>,
    picasa_appdata_dir: Option<String>,
) -> AppResult<PicasaImportPreview> {
    let roots: Vec<PathBuf> = photo_roots.into_iter().map(PathBuf::from).collect();
    let appdata = picasa_appdata_dir
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    tokio::task::spawn_blocking(move || {
        preview_picasa_import_with_progress(&roots, appdata.as_deref(), |evt| {
            let _ = app.emit("import-progress", evt);
        })
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))?
}

#[tauri::command]
pub async fn import_picasa(
    app: AppHandle,
    state: State<'_, AppState>,
    photo_roots: Vec<String>,
    picasa_appdata_dir: Option<String>,
) -> AppResult<PicasaImportReport> {
    let db = Arc::clone(&state.db);
    let roots: Vec<PathBuf> = photo_roots.into_iter().map(PathBuf::from).collect();
    let appdata = picasa_appdata_dir
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);

    let report = tokio::task::spawn_blocking(move || {
        run_picasa_import(&db, &roots, appdata.as_deref(), |evt| {
            let _ = app.emit("import-progress", evt);
        })
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))??;

    state.mark_backup_dirty();
    Ok(report)
}

#[tauri::command]
pub fn list_albums(state: State<'_, AppState>, sort: Option<String>) -> AppResult<Vec<AlbumSummary>> {
    let sort_key = sort.unwrap_or_else(|| {
        state
            .db
            .get_settings()
            .map(|s| s.album_sort)
            .unwrap_or_else(|_| "date_desc".to_string())
    });
    state.db.list_albums(&sort_key)
}

#[tauri::command]
pub fn create_album(
    state: State<'_, AppState>,
    name: String,
    description: Option<String>,
    album_date: Option<String>,
    album_date_display: Option<String>,
) -> AppResult<AlbumSummary> {
    let album = state.db.create_album(
        &name,
        description.as_deref().unwrap_or(""),
        album_date.as_deref(),
        album_date_display.as_deref(),
    )?;
    state.mark_backup_dirty();
    Ok(album)
}

#[tauri::command]
pub fn update_album(
    state: State<'_, AppState>,
    album_id: i64,
    name: String,
    description: String,
    album_date: Option<String>,
    album_date_display: Option<String>,
) -> AppResult<AlbumSummary> {
    let album = state.db.update_album(
        album_id,
        &name,
        &description,
        album_date.as_deref(),
        album_date_display.as_deref(),
    )?;
    state.mark_backup_dirty();
    Ok(album)
}

#[tauri::command]
pub fn delete_album(state: State<'_, AppState>, album_id: i64) -> AppResult<()> {
    state.db.delete_album(album_id)?;
    state.mark_backup_dirty();
    Ok(())
}

#[tauri::command]
pub async fn get_album_items(state: State<'_, AppState>, album_id: i64) -> AppResult<Vec<MediaItemDto>> {
    let db = Arc::clone(&state.db);
    let thumbs = Arc::clone(&state.thumbs);
    tokio::task::spawn_blocking(move || {
        let items = db.get_album_items(album_id)?;
        let ids: Vec<i64> = items.iter().take(60).map(|i| i.id).collect();
        thumbs.prioritize(&ids);
        thumbs.prioritize_dates(&ids);
        Ok(items)
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))?
}

#[tauri::command]
pub fn reorder_album_items(
    state: State<'_, AppState>,
    album_id: i64,
    ordered_media_ids: Vec<i64>,
) -> AppResult<()> {
    state.db.reorder_album_items(album_id, &ordered_media_ids)?;
    state.mark_backup_dirty();
    Ok(())
}

#[tauri::command]
pub fn add_items_to_album(
    state: State<'_, AppState>,
    album_id: i64,
    media_ids: Vec<i64>,
) -> AppResult<usize> {
    let added = state.db.add_items_to_album(album_id, &media_ids)?;
    if added > 0 {
        state.mark_backup_dirty();
    }
    Ok(added)
}

#[tauri::command]
pub fn remove_items_from_album(
    state: State<'_, AppState>,
    album_id: i64,
    media_ids: Vec<i64>,
) -> AppResult<usize> {
    let removed = state.db.remove_items_from_album(album_id, &media_ids)?;
    if removed > 0 {
        state.mark_backup_dirty();
    }
    Ok(removed)
}

#[tauri::command]
pub async fn get_folder_tree(state: State<'_, AppState>) -> AppResult<Vec<FolderNode>> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || db.get_folder_tree())
        .await
        .map_err(|e| AppError::InvalidInput(e.to_string()))?
}

#[tauri::command]
pub fn toggle_folder_pin(state: State<'_, AppState>, folder_id: i64) -> AppResult<bool> {
    let pinned = state.db.toggle_folder_pin(folder_id)?;
    state.mark_backup_dirty();
    Ok(pinned)
}

#[tauri::command]
pub async fn get_folder_items(
    state: State<'_, AppState>,
    folder_id: i64,
    media_filter: Option<String>,
    sort: Option<String>,
) -> AppResult<Vec<MediaItemDto>> {
    let db = Arc::clone(&state.db);
    let thumbs = Arc::clone(&state.thumbs);
    tokio::task::spawn_blocking(move || {
        let items = db.get_folder_items(folder_id, media_filter.as_deref(), sort.as_deref())?;
        let ids: Vec<i64> = items.iter().take(60).map(|i| i.id).collect();
        thumbs.prioritize(&ids);
        thumbs.prioritize_dates(&ids);
        Ok(items)
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))?
}

#[tauri::command]
pub async fn list_media_by_type(
    state: State<'_, AppState>,
    media_type: Option<String>,
) -> AppResult<Vec<MediaItemDto>> {
    let db = Arc::clone(&state.db);
    let thumbs = Arc::clone(&state.thumbs);
    tokio::task::spawn_blocking(move || {
        let items = db.list_media_by_type(media_type.as_deref())?;
        let ids: Vec<i64> = items.iter().take(60).map(|i| i.id).collect();
        thumbs.prioritize(&ids);
        Ok(items)
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))?
}

#[tauri::command]
pub async fn search_media(
    state: State<'_, AppState>,
    query: String,
    media_filter: Option<String>,
) -> AppResult<Vec<MediaItemDto>> {
    let db = Arc::clone(&state.db);
    let thumbs = Arc::clone(&state.thumbs);
    tokio::task::spawn_blocking(move || {
        let items = db.search_media(&query, media_filter.as_deref())?;
        let ids: Vec<i64> = items.iter().take(60).map(|i| i.id).collect();
        thumbs.prioritize(&ids);
        Ok(items)
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))?
}

#[tauri::command]
pub async fn get_timeline_buckets(
    state: State<'_, AppState>,
    media_filter: Option<String>,
) -> AppResult<Vec<TimelineMonthBucket>> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || db.get_timeline_buckets(media_filter.as_deref()))
        .await
        .map_err(|e| AppError::InvalidInput(e.to_string()))?
}

#[tauri::command]
pub async fn list_media_by_date_range(
    state: State<'_, AppState>,
    date_from: Option<String>,
    date_to: Option<String>,
    media_filter: Option<String>,
    sort: Option<String>,
) -> AppResult<DateRangeResult> {
    let db = Arc::clone(&state.db);
    let thumbs = Arc::clone(&state.thumbs);
    tokio::task::spawn_blocking(move || {
        let res = db.list_media_by_date_range(
            date_from.as_deref(),
            date_to.as_deref(),
            media_filter.as_deref(),
            sort.as_deref(),
            Some(3000),
        )?;
        let ids: Vec<i64> = res.items.iter().take(60).map(|i| i.id).collect();
        thumbs.prioritize(&ids);
        thumbs.prioritize_dates(&ids);
        Ok(res)
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))?
}

#[tauri::command]
pub async fn search_all(
    state: State<'_, AppState>,
    query: String,
    media_filter: Option<String>,
) -> AppResult<SearchResults> {
    let db = Arc::clone(&state.db);
    let thumbs = Arc::clone(&state.thumbs);
    tokio::task::spawn_blocking(move || {
        let res = db.search_all(&query, media_filter.as_deref())?;
        let ids: Vec<i64> = res.media.iter().take(60).map(|i| i.id).collect();
        thumbs.prioritize(&ids);
        Ok(res)
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))?
}

#[tauri::command]
pub fn rotate_media(
    state: State<'_, AppState>,
    media_id: i64,
    delta_degrees: i32,
) -> AppResult<i32> {
    let new_rot = state.db.rotate_media(media_id, delta_degrees)?;
    state.thumbs.invalidate_thumb(media_id);
    state.thumbs.prioritize(&[media_id]);
    state.mark_backup_dirty();
    Ok(new_rot)
}

#[tauri::command]
pub fn update_caption(state: State<'_, AppState>, media_id: i64, caption: String) -> AppResult<()> {
    state.db.update_caption(media_id, &caption)?;
    state.mark_backup_dirty();
    Ok(())
}

#[tauri::command]
pub fn update_media_date(
    state: State<'_, AppState>,
    media_id: i64,
    user_taken_at: Option<String>,
) -> AppResult<Option<String>> {
    let effective = state
        .db
        .update_media_date(media_id, user_taken_at.as_deref())?;
    state.mark_backup_dirty();
    Ok(effective)
}

#[tauri::command]
pub fn prioritize_thumbnails(state: State<'_, AppState>, media_ids: Vec<i64>) {
    state.thumbs.prioritize(&media_ids);
}

#[tauri::command]
pub fn get_albums_for_media(state: State<'_, AppState>, media_id: i64) -> AppResult<Vec<i64>> {
    state.db.get_albums_for_media(media_id)
}

#[tauri::command]
pub fn get_undo_state(state: State<'_, AppState>) -> AppResult<UndoState> {
    state.db.get_undo_state()
}

#[tauri::command]
pub fn undo_last_action(state: State<'_, AppState>) -> AppResult<UndoResult> {
    let res = state.db.undo_last_action()?;
    if let Some(mid) = res.affected_media_id {
        if res.action_type.as_deref() == Some("rotate_media") {
            state.thumbs.invalidate_thumb(mid);
            state.thumbs.prioritize(&[mid]);
        }
    }
    if res.undone {
        state.mark_backup_dirty();
    }
    Ok(res)
}

#[tauri::command]
pub async fn get_removable_drives(state: State<'_, AppState>) -> AppResult<Vec<RemovableDrive>> {
    let mut excluded: Vec<PathBuf> = state
        .db
        .list_roots()
        .unwrap_or_default()
        .into_iter()
        .map(|r| PathBuf::from(r.path))
        .collect();
    if let Some(bdir) = state.effective_backup_dir() {
        excluded.push(bdir);
    }
    tokio::task::spawn_blocking(move || list_removable_drives(&excluded))
        .await
        .map_err(|e| AppError::InvalidInput(e.to_string()))
}

#[tauri::command]
pub fn estimate_export(
    state: State<'_, AppState>,
    album_id: i64,
    destination_dir: Option<String>,
    quality: String,
    include_videos: bool,
) -> AppResult<ExportEstimate> {
    let dest = destination_dir.filter(|s| !s.is_empty()).map(PathBuf::from);
    estimate_album_export(&state.db, album_id, dest.as_deref(), &quality, include_videos)
}

#[tauri::command]
pub async fn run_export_album(
    app: AppHandle,
    state: State<'_, AppState>,
    options: ExportOptions,
) -> AppResult<ExportReport> {
    state.export_cancel.store(false, Ordering::Relaxed);
    let db = Arc::clone(&state.db);
    let cancel = Arc::clone(&state.export_cancel);

    tokio::task::spawn_blocking(move || {
        export_album(&db, &options, &cancel, |evt| {
            let _ = app.emit("export-progress", evt);
        })
    })
    .await
    .map_err(|e| AppError::InvalidInput(e.to_string()))?
}

#[tauri::command]
pub fn cancel_export(state: State<'_, AppState>) {
    state.export_cancel.store(true, Ordering::Relaxed);
}

#[tauri::command]
pub fn open_in_file_manager(path: String) -> AppResult<()> {
    let p = Path::new(&path);
    if !p.exists() {
        return Err(AppError::NotFound(path));
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(p).spawn()?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer").arg(p).spawn()?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open").arg(p).spawn()?;
    }
    Ok(())
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> AppResult<AppSettings> {
    state.db.get_settings()
}

#[tauri::command]
pub fn save_settings(state: State<'_, AppState>, settings: AppSettings) -> AppResult<AppSettings> {
    state.db.save_settings(&settings)?;
    state.db.get_settings()
}

#[tauri::command]
pub async fn run_backup_now(
    state: State<'_, AppState>,
    custom_dir: Option<String>,
) -> AppResult<BackupInfo> {
    let dir = custom_dir
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| state.effective_backup_dir())
        .ok_or_else(|| {
            AppError::InvalidInput(
                "Kein Backup-Ordner konfiguriert oder NAS nicht verbunden".into(),
            )
        })?;
    let db = Arc::clone(&state.db);
    let info = tokio::task::spawn_blocking(move || db.create_backup(&dir))
        .await
        .map_err(|e| AppError::InvalidInput(e.to_string()))??;
    state.backup_dirty.store(false, Ordering::Relaxed);
    Ok(info)
}

#[tauri::command]
pub fn list_backups(state: State<'_, AppState>) -> AppResult<Vec<BackupInfo>> {
    let Some(dir) = state.effective_backup_dir() else {
        return Ok(vec![]);
    };
    Database::list_backups(&dir)
}

#[tauri::command]
pub fn restore_backup(state: State<'_, AppState>, backup_path: String) -> AppResult<()> {
    state.db.restore_from_backup(Path::new(&backup_path))
}

#[tauri::command]
pub fn set_presentation_mode(
    window: WebviewWindow,
    state: State<'_, AppState>,
    active: bool,
) -> AppResult<()> {
    if active {
        let already_active = state.presentation_active.swap(true, Ordering::SeqCst);
        if !already_active {
            let was_fs = window.is_fullscreen().unwrap_or(false);
            state
                .was_fullscreen_before_presentation
                .store(was_fs, Ordering::SeqCst);
            if !was_fs {
                let _ = window.set_fullscreen(true);
            }
        }

        // Prevent display sleep while presenting on a TV:
        // - macOS: `/usr/bin/caffeinate -d -i -w <pid>` (auto-exits if app terminates)
        // - Linux: `systemd-inhibit --what=idle ... sleep infinity` (killed cleanly on exit)
        // - Windows: `SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED)`
        #[cfg(target_os = "macos")]
        if let Ok(mut guard) = state.caffeinate_child.lock() {
            if guard.is_none() {
                let pid = std::process::id().to_string();
                if let Ok(child) = std::process::Command::new("/usr/bin/caffeinate")
                    .args(["-d", "-i", "-w", &pid])
                    .spawn()
                {
                    *guard = Some(child);
                }
            }
        }
        #[cfg(target_os = "linux")]
        if let Ok(mut guard) = state.caffeinate_child.lock() {
            if guard.is_none() {
                if let Ok(child) = std::process::Command::new("systemd-inhibit")
                    .args([
                        "--what=idle",
                        "--who=PhotoHaus",
                        "--why=Presentation",
                        "--mode=block",
                        "sleep",
                        "infinity",
                    ])
                    .spawn()
                {
                    *guard = Some(child);
                }
            }
        }
        #[cfg(target_os = "windows")]
        win_sleep::prevent_sleep();
    } else {
        let was_active = state.presentation_active.swap(false, Ordering::SeqCst);
        state.stop_presentation_sleep_guard();
        if was_active {
            let was_fs = state
                .was_fullscreen_before_presentation
                .swap(false, Ordering::SeqCst);
            if !was_fs {
                let _ = window.set_fullscreen(false);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn check_for_update() -> AppResult<UpdateCheckResult> {
    tokio::task::spawn_blocking(check_github_update)
        .await
        .map_err(|e| AppError::Update(e.to_string()))?
}

#[tauri::command]
pub async fn apply_update(app: AppHandle, state: State<'_, AppState>) -> AppResult<String> {
    // Create a safety backup right before applying the update
    let db = Arc::clone(&state.db);
    let bdir = state.effective_backup_dir();
    let app_data_dir = state.app_data_dir.clone();

    let version = tokio::task::spawn_blocking(move || {
        if let Some(dir) = bdir {
            let _ = db.create_backup(&dir);
        }
        install_github_update(&app_data_dir)
    })
    .await
    .map_err(|e| AppError::Update(e.to_string()))??;

    #[cfg(target_os = "macos")]
    app.exit(0);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
    Ok(version)
}
