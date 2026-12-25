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
use crate::media::thumbnails::ThumbnailService;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::Manager;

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

    // Background periodic backup thread (runs every 5 minutes if edits happened and NAS backup dir is available)
    {
        let db_bg = Arc::clone(&db);
        let dirty_bg = Arc::clone(&backup_dirty);
        std::thread::Builder::new()
            .name("photohaus-autobackup".into())
            .spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(300));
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
                                    // Retry later if NAS was temporarily offline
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

    let app_state = AppState {
        db: Arc::clone(&db),
        thumbs: Arc::clone(&thumbs),
        app_data_dir,
        export_cancel,
        backup_dirty: Arc::clone(&backup_dirty),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app_state)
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
            commands::search_media,
            commands::rotate_media,
            commands::update_caption,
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
            commands::apply_nas_update,
        ])
        .build(tauri::generate_context!())
        .expect("PhotoHaus konnte nicht gestartet werden")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                // Flush pending backup on clean quit
                if let Some(state) = app_handle.try_state::<AppState>() {
                    if state.backup_dirty.swap(false, Ordering::Relaxed) {
                        if let Some(dir) = state.effective_backup_dir() {
                            let _ = state.db.create_backup(&dir);
                        }
                    }
                }
            }
        });
}
