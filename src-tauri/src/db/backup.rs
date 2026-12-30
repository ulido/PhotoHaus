use crate::db::Database;
use crate::error::{AppError, AppResult};
use chrono::Utc;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_BACKUPS_TO_KEEP: usize = 10;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub filename: String,
    pub path: String,
    pub size_bytes: u64,
    pub created_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct PortableLibrarySnapshot {
    exported_at: String,
    app_version: String,
    roots: Vec<PortableRoot>,
    albums: Vec<PortableAlbum>,
    media_annotations: Vec<PortableAnnotation>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PortableRoot {
    name: String,
    path: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct PortableAlbum {
    name: String,
    description: String,
    album_date: Option<String>,
    album_date_display: Option<String>,
    picasa_uid: Option<String>,
    ordered_items: Vec<PortableAlbumItem>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PortableAlbumItem {
    position: i64,
    root_name: String,
    rel_path: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct PortableAnnotation {
    root_name: String,
    rel_path: String,
    user_rotation: i32,
    caption: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    user_taken_at: Option<String>,
}

impl Database {
    /// Creates an atomic SQLite backup (via VACUUM INTO) + human-readable JSON snapshot
    /// inside `backup_dir` (strictly separate from any photo directory).
    pub fn create_backup(&self, backup_dir: &Path) -> AppResult<BackupInfo> {
        std::fs::create_dir_all(backup_dir)?;

        let timestamp = Utc::now().format("%Y-%m-%d_%H%M%S").to_string();
        let db_filename = format!("photohaus-backup-{timestamp}.db");
        let tmp_db = backup_dir.join(format!(".{db_filename}.tmp"));
        let final_db = backup_dir.join(&db_filename);

        if tmp_db.exists() {
            let _ = std::fs::remove_file(&tmp_db);
        }

        // 1. Atomic SQLite snapshot using VACUUM INTO
        let snapshot = self.with_conn(|conn| {
            let escaped = tmp_db.to_string_lossy().replace('\'', "''");
            conn.execute(&format!("VACUUM INTO '{escaped}'"), [])?;

            // 2. Build portable JSON snapshot of albums, exact photo order, captions, and rotations
            let mut roots_stmt = conn.prepare("SELECT name, path FROM library_roots ORDER BY id ASC")?;
            let roots = roots_stmt
                .query_map([], |r| {
                    Ok(PortableRoot {
                        name: r.get(0)?,
                        path: r.get(1)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;

            let mut album_stmt = conn.prepare(
                "SELECT id, name, description, album_date, album_date_display, picasa_uid FROM albums ORDER BY id ASC",
            )?;
            let album_rows: Vec<(i64, String, String, Option<String>, Option<String>, Option<String>)> =
                album_stmt
                    .query_map([], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;

            let mut item_stmt = conn.prepare(
                "SELECT ai.position, r.name, m.rel_path
                 FROM album_items ai
                 JOIN media_items m ON m.id = ai.media_id
                 JOIN library_roots r ON r.id = m.root_id
                 WHERE ai.album_id = ?1
                 ORDER BY ai.position ASC",
            )?;

            let mut albums = Vec::with_capacity(album_rows.len());
            for (aid, name, description, album_date, album_date_display, picasa_uid) in album_rows {
                let ordered_items = item_stmt
                    .query_map(params![aid], |r| {
                        Ok(PortableAlbumItem {
                            position: r.get(0)?,
                            root_name: r.get(1)?,
                            rel_path: r.get(2)?,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                albums.push(PortableAlbum {
                    name,
                    description,
                    album_date,
                    album_date_display,
                    picasa_uid,
                    ordered_items,
                });
            }

            let mut ann_stmt = conn.prepare(
                "SELECT r.name, m.rel_path, m.user_rotation, m.caption, m.user_taken_at
                 FROM media_items m
                 JOIN library_roots r ON r.id = m.root_id
                 WHERE m.user_rotation != 0 OR m.caption != '' OR m.user_taken_at IS NOT NULL",
            )?;
            let media_annotations = ann_stmt
                .query_map([], |r| {
                    Ok(PortableAnnotation {
                        root_name: r.get(0)?,
                        rel_path: r.get(1)?,
                        user_rotation: r.get(2)?,
                        caption: r.get(3)?,
                        user_taken_at: r.get(4)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;

            Ok(PortableLibrarySnapshot {
                exported_at: Utc::now().to_rfc3339(),
                app_version: env!("CARGO_PKG_VERSION").to_string(),
                roots,
                albums,
                media_annotations,
            })
        })?;

        crate::db::replace_file(&tmp_db, &final_db)?;

        // Write human-readable JSON atomically
        let tmp_json = backup_dir.join(".photohaus-albums-latest.json.tmp");
        let final_json = backup_dir.join("photohaus-albums-latest.json");
        let json_bytes = serde_json::to_vec_pretty(&snapshot)?;
        std::fs::write(&tmp_json, json_bytes)?;
        crate::db::replace_file(&tmp_json, &final_json)?;

        // Prune older snapshots beyond MAX_BACKUPS_TO_KEEP
        prune_old_backups(backup_dir, MAX_BACKUPS_TO_KEEP);

        let now = Utc::now().to_rfc3339();
        let _ = self.set_setting("last_backup_at", &now);

        let meta = std::fs::metadata(&final_db)?;
        Ok(BackupInfo {
            filename: db_filename,
            path: final_db.to_string_lossy().to_string(),
            size_bytes: meta.len(),
            created_at: now,
        })
    }

    pub fn list_backups(backup_dir: &Path) -> AppResult<Vec<BackupInfo>> {
        if !backup_dir.exists() {
            return Ok(vec![]);
        }
        let mut list = Vec::new();
        for entry in std::fs::read_dir(backup_dir)? {
            let entry = entry?;
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                if name.starts_with("photohaus-backup-") && name.ends_with(".db") {
                    if let Ok(meta) = entry.metadata() {
                        let created = meta
                            .modified()
                            .ok()
                            .map(|t| chrono::DateTime::<Utc>::from(t).to_rfc3339())
                            .unwrap_or_default();
                        list.push(BackupInfo {
                            filename: name.to_string(),
                            path: path.to_string_lossy().to_string(),
                            size_bytes: meta.len(),
                            created_at: created,
                        });
                    }
                }
            }
        }
        list.sort_by(|a, b| b.filename.cmp(&a.filename));
        Ok(list)
    }

    /// Safely restores a SQLite backup file after validating its integrity.
    pub fn restore_from_backup(&self, backup_file: &Path) -> AppResult<()> {
        if !backup_file.exists() {
            return Err(AppError::NotFound(backup_file.to_string_lossy().to_string()));
        }

        // Validate backup file is a healthy SQLite DB with expected tables
        {
            let check_conn = rusqlite::Connection::open_with_flags(
                backup_file,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?;
            let integrity: String =
                check_conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
            if integrity.to_lowercase() != "ok" {
                return Err(AppError::InvalidInput(format!(
                    "Backup-Datei ist beschädigt: {integrity}"
                )));
            }
            let _: i64 = check_conn.query_row("SELECT COUNT(*) FROM albums", [], |r| r.get(0))?;
        }

        let live_path = self.db_path().to_path_buf();
        let safety_copy = live_path.with_extension("db.pre-restore");
        let _ = std::fs::copy(&live_path, &safety_copy);

        // Remove stale WAL/SHM files before swapping in restored DB
        let wal = PathBuf::from(format!("{}-wal", live_path.display()));
        let shm = PathBuf::from(format!("{}-shm", live_path.display()));
        let tmp_restore = live_path.with_extension("db.restoring");
        std::fs::copy(backup_file, &tmp_restore)?;

        // Replace live file and reopen connection
        {
            let mut guard = self
                .conn
                .lock()
                .map_err(|_| AppError::InvalidInput("Datenbank-Lock fehlgeschlagen".into()))?;
            // Switch temporarily to an in-memory connection so the file handle is released
            *guard = rusqlite::Connection::open_in_memory()?;
        }

        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(&shm);
        crate::db::replace_file(&tmp_restore, &live_path)?;
        self.reopen_from_disk()?;
        Ok(())
    }
}

fn prune_old_backups(backup_dir: &Path, keep: usize) {
    if let Ok(mut list) = Database::list_backups(backup_dir) {
        if list.len() > keep {
            for old in list.drain(keep..) {
                let _ = std::fs::remove_file(old.path);
            }
        }
    }
}
