pub mod commands;
pub mod db;
pub mod error;
pub mod export;
pub mod media;
pub mod picasa;
pub mod updater;

use crate::commands::AppState;
use crate::db::{default_app_data_dir, Database};
use crate::media::protocol::handle_protocol_request;
use crate::media::scanner::{scan_all_roots_fast, LibraryUpdatedEvent};
use crate::media::thumbnails::ThumbnailService;
use crate::picasa::importer::backfill_picasa_text_overlays_once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_data_dir = default_app_data_dir();
    let db_path = app_data_dir.join("photohaus.db");
    let db = Arc::new(
        Database::open(&db_path)
            .expect("PhotoHaus-Datenbank konnte nicht geöffnet werden"),
    );
    let thumbs = Arc::new(ThumbnailService::new(&app_data_dir));
    thumbs.start_workers(Arc::clone(&db));

    let backup_dirty = Arc::new(AtomicBool::new(false));
    let export_cancel = Arc::new(AtomicBool::new(false));
    let scan_cancel = Arc::new(AtomicBool::new(false));
    let scan_running = Arc::new(AtomicBool::new(false));
    let shutdown = Arc::new(AtomicBool::new(false));

    // Background periodic backup thread (runs every 5 minutes if edits happened and NAS backup dir is available)
    {
        let db_bg = Arc::clone(&db);
        let dirty_bg = Arc::clone(&backup_dirty);
        let shutdown_bg = Arc::clone(&shutdown);
        std::thread::Builder::new()
            .name("photohaus-autobackup".into())
            .spawn(move || loop {
                for _ in 0..300 {
                    if shutdown_bg.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
                if dirty_bg.swap(false, Ordering::Relaxed) {
                    if let Ok(settings) = db_bg.get_settings() {
                        if settings.backup_enabled {
                            let target = settings.backup_dir.map(std::path::PathBuf::from).or_else(|| {
                                db_bg.list_roots().ok().and_then(|roots| {
                                    roots
                                        .into_iter()
                                        .find(|r| r.online)
                                        .map(|r| std::path::PathBuf::from(r.path).join("_PhotoHaus_Backup"))
                                })
                            });
                            if let Some(dir) = target {
                                if db_bg.create_backup(&dir).is_err() {
                                    dirty_bg.store(true, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                }
            })
            .ok();
    }

    let db_proto = Arc::clone(&db);
    let thumbs_proto = Arc::clone(&thumbs);

    let db_watch = Arc::clone(&db);
    let thumbs_watch = Arc::clone(&thumbs);
    let scan_cancel_watch = Arc::clone(&scan_cancel);
    let scan_running_watch = Arc::clone(&scan_running);
    let shutdown_watch = Arc::clone(&shutdown);
    let db_dates = Arc::clone(&db);
    let thumbs_dates = Arc::clone(&thumbs);
    let shutdown_dates = Arc::clone(&shutdown);

    let app_state = AppState {
        db: Arc::clone(&db),
        thumbs: Arc::clone(&thumbs),
        app_data_dir,
        export_cancel,
        scan_cancel: Arc::clone(&scan_cancel),
        scan_running: Arc::clone(&scan_running),
        shutdown: Arc::clone(&shutdown),
        backup_dirty: Arc::clone(&backup_dirty),
        presentation_active: AtomicBool::new(false),
        was_fullscreen_before_presentation: AtomicBool::new(false),
        caffeinate_child: Mutex::new(None),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app_state)
        .setup(move |app| {
            // Polite background capture-date backfill (EXIF / video creation_time / CXF date)
            let dates_handle = app.handle().clone();
            thumbs_dates.start_date_backfill_worker(
                db_dates,
                shutdown_dates,
                move |updated_count| {
                    let _ = dates_handle.emit("library-dates-updated", updated_count);
                },
            );

            // Smart Live Watcher:
            // 1. After 4s startup grace period: runs ONE fast dir_mtime incremental scan across all roots.
            // 2. Every 30s thereafter: checks ONLY Pinned folders + top-level/newest folders (~10-25 stats = ~30ms)
            //    so new iPhone photos & new folders appear automatically without user intervention!
            let handle = app.handle().clone();
            std::thread::Builder::new()
                .name("photohaus-live-watcher".into())
                .spawn(move || {
                    for _ in 0..4 {
                        if shutdown_watch.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_secs(1));
                    }

                    // One-time backfill of Picasa .picasa.ini text overlays on existing libraries
                    if !shutdown_watch.load(Ordering::Relaxed) {
                        if let Ok(updated_text) = backfill_picasa_text_overlays_once(&db_watch) {
                            if updated_text > 0 {
                                let _ = handle.emit("library-dates-updated", updated_text);
                            }
                        }
                    }

                    // Initial fast startup scan (skips unchanged folders!)
                    if !shutdown_watch.load(Ordering::Relaxed)
                        && scan_running_watch
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                    {
                        scan_cancel_watch.store(false, Ordering::Relaxed);
                        let res = scan_all_roots_fast(&db_watch, false, Some(&scan_cancel_watch));
                        scan_running_watch.store(false, Ordering::SeqCst);
                        if let Ok(outcome) = res {
                            for &mid in &outcome.removed_media_ids {
                                thumbs_watch.invalidate_thumb(mid);
                            }
                            if outcome.summary.new_files > 0
                                || outcome.summary.updated_files > 0
                                || outcome.summary.removed_files > 0
                            {
                                if !outcome.new_media_ids.is_empty() {
                                    thumbs_watch.prioritize(&outcome.new_media_ids);
                                    thumbs_watch.prioritize_dates(&outcome.new_media_ids);
                                }
                                let _ = handle.emit(
                                    "library-updated",
                                    LibraryUpdatedEvent {
                                        new_files: outcome.summary.new_files,
                                        updated_files: outcome.summary.updated_files,
                                        removed_files: outcome.summary.removed_files,
                                        new_media_ids: outcome.new_media_ids,
                                    },
                                );
                            }
                        }
                    }

                    // Tier 1 live hot-folder watcher every 30s
                    loop {
                        for _ in 0..30 {
                            if shutdown_watch.load(Ordering::Relaxed) {
                                return;
                            }
                            std::thread::sleep(std::time::Duration::from_secs(1));
                        }
                        if shutdown_watch.load(Ordering::Relaxed) {
                            return;
                        }
                        if scan_running_watch
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_err()
                        {
                            continue;
                        }
                        scan_cancel_watch.store(false, Ordering::Relaxed);
                        let res = scan_all_roots_fast(&db_watch, true, Some(&scan_cancel_watch));
                        scan_running_watch.store(false, Ordering::SeqCst);
                        if let Ok(outcome) = res {
                            for &mid in &outcome.removed_media_ids {
                                thumbs_watch.invalidate_thumb(mid);
                            }
                            if outcome.summary.new_files > 0
                                || outcome.summary.updated_files > 0
                                || outcome.summary.removed_files > 0
                            {
                                if !outcome.new_media_ids.is_empty() {
                                    thumbs_watch.prioritize(&outcome.new_media_ids);
                                    thumbs_watch.prioritize_dates(&outcome.new_media_ids);
                                }
                                let _ = handle.emit(
                                    "library-updated",
                                    LibraryUpdatedEvent {
                                        new_files: outcome.summary.new_files,
                                        updated_files: outcome.summary.updated_files,
                                        removed_files: outcome.summary.removed_files,
                                        new_media_ids: outcome.new_media_ids,
                                    },
                                );
                            }
                        }
                    }
                })
                .ok();
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("photohaus", move |_ctx, request, responder| {
            let db_req = Arc::clone(&db_proto);
            let thumbs_req = Arc::clone(&thumbs_proto);
            std::thread::spawn(move || {
                let response = handle_protocol_request(&db_req, &thumbs_req, request);
                responder.respond(response);
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_library_status,
            commands::add_library_root,
            commands::remove_library_root,
            commands::scan_library,
            commands::deep_scan_library,
            commands::cancel_scan,
            commands::preview_picasa,
            commands::import_picasa,
            commands::list_albums,
            commands::create_album,
            commands::update_album,
            commands::delete_album,
            commands::get_album_items,
            commands::reorder_album_items,
            commands::add_items_to_album,
            commands::remove_items_from_album,
            commands::get_folder_tree,
            commands::toggle_folder_pin,
            commands::get_folder_items,
            commands::list_media_by_type,
            commands::get_timeline_buckets,
            commands::list_media_by_date_range,
            commands::search_media,
            commands::search_all,
            commands::rotate_media,
            commands::update_caption,
            commands::update_media_date,
            commands::prioritize_thumbnails,
            commands::get_albums_for_media,
            commands::get_undo_state,
            commands::undo_last_action,
            commands::get_removable_drives,
            commands::estimate_export,
            commands::run_export_album,
            commands::cancel_export,
            commands::open_in_file_manager,
            commands::get_settings,
            commands::save_settings,
            commands::run_backup_now,
            commands::list_backups,
            commands::restore_backup,
            commands::check_for_update,
            commands::apply_update,
            commands::set_presentation_mode,
        ])
        .build(tauri::generate_context!())
        .expect("PhotoHaus konnte nicht gestartet werden")
        .run(|app_handle, event| match event {
            tauri::RunEvent::WindowEvent {
                event: tauri::WindowEvent::CloseRequested { .. },
                ..
            }
            | tauri::RunEvent::ExitRequested { .. } => {
                // Immediately cancel any active scan/export so closing the app NEVER hangs!
                if let Some(state) = app_handle.try_state::<AppState>() {
                    state.shutdown.store(true, Ordering::SeqCst);
                    state.scan_cancel.store(true, Ordering::SeqCst);
                    state.export_cancel.store(true, Ordering::SeqCst);
                    state.stop_presentation_sleep_guard();
                }
            }
            tauri::RunEvent::Exit => {
                if let Some(state) = app_handle.try_state::<AppState>() {
                    state.shutdown.store(true, Ordering::SeqCst);
                    state.scan_cancel.store(true, Ordering::SeqCst);
                    state.stop_presentation_sleep_guard();
                    if state.backup_dirty.swap(false, Ordering::Relaxed) {
                        if let Some(dir) = state.effective_backup_dir() {
                            let _ = state.db.create_backup(&dir);
                        }
                    }
                }
            }
            _ => {}
        });
}
