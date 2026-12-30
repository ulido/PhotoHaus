pub mod albums;
pub mod backup;
pub mod media;
pub mod undo;

use crate::error::{AppError, AppResult};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub struct Database {
    conn: Mutex<Connection>,
    db_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRoot {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub last_scan_at: Option<String>,
    pub online: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub language: String,             // "de" | "en"
    pub theme: String,                // "light" | "dark"
    pub thumb_size: u32,              // 120..360 px
    pub album_sort: String,           // "date_desc" | "name_asc"
    pub sidebar_tab: String,          // "albums" | "folders"
    pub folder_view_mode: String,     // "flat_date" | "tree_alpha"
    pub folder_photo_sort: String,    // "newest" | "oldest"
    pub last_view: Option<String>,    // e.g. "album:12" | "folder:5"
    pub backup_enabled: bool,
    pub backup_dir: Option<String>,
    pub update_dir: Option<String>,
    pub last_backup_at: Option<String>,
    pub slideshow_interval_sec: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "de".to_string(),
            theme: "light".to_string(),
            thumb_size: 200,
            album_sort: "date_desc".to_string(),
            sidebar_tab: "albums".to_string(),
            folder_view_mode: "flat_date".to_string(),
            folder_photo_sort: "newest".to_string(),
            last_view: None,
            backup_enabled: true,
            backup_dir: None,
            update_dir: None,
            last_backup_at: None,
            slideshow_interval_sec: 4,
        }
    }
}

const SCHEMA_SQL: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 10000;

CREATE TABLE IF NOT EXISTS library_roots (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    path TEXT NOT NULL UNIQUE,
    last_scan_at TEXT
);

CREATE TABLE IF NOT EXISTS folders (
    id INTEGER PRIMARY KEY,
    root_id INTEGER NOT NULL REFERENCES library_roots(id) ON DELETE CASCADE,
    rel_path TEXT NOT NULL,
    parent_id INTEGER REFERENCES folders(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    dir_mtime INTEGER,
    pinned INTEGER NOT NULL DEFAULT 0,
    UNIQUE(root_id, rel_path)
);

CREATE TABLE IF NOT EXISTS media_items (
    id INTEGER PRIMARY KEY,
    root_id INTEGER NOT NULL REFERENCES library_roots(id) ON DELETE CASCADE,
    folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    rel_path TEXT NOT NULL,
    filename TEXT NOT NULL,
    media_type TEXT NOT NULL CHECK(media_type IN ('photo', 'video', 'collage')),
    file_size INTEGER NOT NULL,
    file_mtime INTEGER NOT NULL,
    width INTEGER,
    height INTEGER,
    duration_ms INTEGER,
    taken_at TEXT,
    user_taken_at TEXT,
    date_source TEXT NOT NULL DEFAULT 'mtime',
    exif_orientation INTEGER NOT NULL DEFAULT 1,
    user_rotation INTEGER NOT NULL DEFAULT 0 CHECK(user_rotation IN (0, 90, 180, 270)),
    caption TEXT NOT NULL DEFAULT '',
    picasa_uid TEXT,
    collage_source_json TEXT,
    picasa_text_json TEXT,
    thumb_status TEXT NOT NULL DEFAULT 'pending' CHECK(thumb_status IN ('pending', 'ready', 'failed')),
    missing_on_disk INTEGER NOT NULL DEFAULT 0,
    UNIQUE(root_id, rel_path)
);

CREATE TABLE IF NOT EXISTS albums (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    album_date TEXT,
    album_date_display TEXT,
    cover_media_id INTEGER REFERENCES media_items(id) ON DELETE SET NULL,
    picasa_uid TEXT UNIQUE,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    last_used_at TEXT
);

CREATE TABLE IF NOT EXISTS album_items (
    album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
    media_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    added_at TEXT NOT NULL,
    PRIMARY KEY (album_id, media_id)
);

CREATE INDEX IF NOT EXISTS idx_album_items_order ON album_items(album_id, position);
CREATE INDEX IF NOT EXISTS idx_media_folder ON media_items(folder_id);
CREATE INDEX IF NOT EXISTS idx_media_folder_taken ON media_items(folder_id, taken_at DESC);
CREATE INDEX IF NOT EXISTS idx_media_type ON media_items(media_type);
CREATE INDEX IF NOT EXISTS idx_media_taken ON media_items(taken_at);
CREATE INDEX IF NOT EXISTS idx_media_picasa_uid ON media_items(picasa_uid);

CREATE TABLE IF NOT EXISTS undo_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    action_type TEXT NOT NULL,
    label_de TEXT NOT NULL,
    label_en TEXT NOT NULL,
    before_json TEXT NOT NULL,
    after_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

impl Database {
    pub fn open(db_path: impl AsRef<Path>) -> AppResult<Self> {
        let db_path = db_path.as_ref().to_path_buf();
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&db_path)?;
        conn.execute_batch(SCHEMA_SQL)?;
        run_migrations(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            db_path,
        })
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn with_conn<F, R>(&self, f: F) -> AppResult<R>
    where
        F: FnOnce(&mut Connection) -> AppResult<R>,
    {
        let mut guard = self
            .conn
            .lock()
            .map_err(|_| AppError::InvalidInput("Datenbank-Lock fehlgeschlagen".into()))?;
        f(&mut guard)
    }

    pub fn reopen_from_disk(&self) -> AppResult<()> {
        let mut guard = self
            .conn
            .lock()
            .map_err(|_| AppError::InvalidInput("Datenbank-Lock fehlgeschlagen".into()))?;
        let new_conn = Connection::open(&self.db_path)?;
        new_conn.execute_batch(SCHEMA_SQL)?;
        run_migrations(&new_conn)?;
        *guard = new_conn;
        Ok(())
    }

    pub fn list_roots(&self) -> AppResult<Vec<LibraryRoot>> {
        self.with_conn(|conn| {
            let mut stmt =
                conn.prepare("SELECT id, name, path, last_scan_at FROM library_roots ORDER BY id ASC")?;
            let rows = stmt
                .query_map([], |row| {
                    let path: String = row.get(2)?;
                    let online = is_root_online(Path::new(&path));
                    Ok(LibraryRoot {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        path,
                        last_scan_at: row.get(3)?,
                        online,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    pub fn add_or_get_root(&self, path: &Path, name: Option<&str>) -> AppResult<LibraryRoot> {
        let path_str = path.to_string_lossy().to_string();
        let display_name = name
            .map(|s| s.to_string())
            .or_else(|| {
                path.file_name()
                    .map(|n| n.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| path_str.clone());

        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO library_roots (name, path) VALUES (?1, ?2)
                 ON CONFLICT(path) DO NOTHING",
                params![display_name, path_str],
            )?;
            let row = conn.query_row(
                "SELECT id, name, path, last_scan_at FROM library_roots WHERE path = ?1",
                params![path_str],
                |r| {
                    let p: String = r.get(2)?;
                    Ok(LibraryRoot {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        online: is_root_online(Path::new(&p)),
                        path: p,
                        last_scan_at: r.get(3)?,
                    })
                },
            )?;
            Ok(row)
        })
    }

    pub fn remove_root(&self, root_id: i64) -> AppResult<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM library_roots WHERE id = ?1", params![root_id])?;
            Ok(())
        })
    }

    pub fn mark_root_scanned(&self, root_id: i64) -> AppResult<()> {
        let now = chrono::Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE library_roots SET last_scan_at = ?1 WHERE id = ?2",
                params![now, root_id],
            )?;
            Ok(())
        })
    }

    pub fn get_setting(&self, key: &str) -> AppResult<Option<String>> {
        self.with_conn(|conn| {
            let val = conn
                .query_row(
                    "SELECT value FROM app_settings WHERE key = ?1",
                    params![key],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(val)
        })
    }

    pub fn set_setting(&self, key: &str, value: &str) -> AppResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
            Ok(())
        })
    }

    pub fn get_settings(&self) -> AppResult<AppSettings> {
        let mut settings = AppSettings::default();
        if let Some(v) = self.get_setting("language")? {
            settings.language = v;
        }
        if let Some(v) = self.get_setting("theme")? {
            settings.theme = v;
        }
        if let Some(v) = self.get_setting("thumb_size")? {
            if let Ok(n) = v.parse::<u32>() {
                settings.thumb_size = n.clamp(120, 360);
            }
        }
        if let Some(v) = self.get_setting("album_sort")? {
            settings.album_sort = v;
        }
        if let Some(v) = self.get_setting("sidebar_tab")? {
            settings.sidebar_tab = v;
        }
        if let Some(v) = self.get_setting("folder_view_mode")? {
            settings.folder_view_mode = v;
        }
        if let Some(v) = self.get_setting("folder_photo_sort")? {
            settings.folder_photo_sort = v;
        }
        settings.last_view = self.get_setting("last_view")?.filter(|s| !s.is_empty());
        if let Some(v) = self.get_setting("backup_enabled")? {
            settings.backup_enabled = v == "true";
        }
        settings.backup_dir = self.get_setting("backup_dir")?.filter(|s| !s.is_empty());
        settings.update_dir = self.get_setting("update_dir")?.filter(|s| !s.is_empty());
        settings.last_backup_at = self.get_setting("last_backup_at")?.filter(|s| !s.is_empty());
        if let Some(v) = self.get_setting("slideshow_interval_sec")? {
            if let Ok(n) = v.parse::<u32>() {
                settings.slideshow_interval_sec = n.clamp(2, 30);
            }
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> AppResult<()> {
        self.set_setting("language", &settings.language)?;
        self.set_setting("theme", &settings.theme)?;
        self.set_setting("thumb_size", &settings.thumb_size.clamp(120, 360).to_string())?;
        self.set_setting("album_sort", &settings.album_sort)?;
        self.set_setting("sidebar_tab", &settings.sidebar_tab)?;
        self.set_setting("folder_view_mode", &settings.folder_view_mode)?;
        self.set_setting("folder_photo_sort", &settings.folder_photo_sort)?;
        self.set_setting("last_view", settings.last_view.as_deref().unwrap_or(""))?;
        self.set_setting("backup_enabled", if settings.backup_enabled { "true" } else { "false" })?;
        self.set_setting("backup_dir", settings.backup_dir.as_deref().unwrap_or(""))?;
        self.set_setting("update_dir", settings.update_dir.as_deref().unwrap_or(""))?;
        self.set_setting(
            "slideshow_interval_sec",
            &settings.slideshow_interval_sec.clamp(2, 30).to_string(),
        )?;
        Ok(())
    }
}

/// Idempotent migrations for existing PhotoHaus databases created by earlier releases.
fn run_migrations(conn: &Connection) -> AppResult<()> {
    let has_pinned: bool = {
        let mut stmt = conn.prepare("PRAGMA table_info(folders)")?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?;
        cols.iter().any(|c| c == "pinned")
    };
    if !has_pinned {
        conn.execute(
            "ALTER TABLE folders ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }

    let has_last_used: bool = {
        let mut stmt = conn.prepare("PRAGMA table_info(albums)")?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?;
        cols.iter().any(|c| c == "last_used_at")
    };
    if !has_last_used {
        conn.execute("ALTER TABLE albums ADD COLUMN last_used_at TEXT", [])?;
    }

    let has_date_source: bool = {
        let mut stmt = conn.prepare("PRAGMA table_info(media_items)")?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?;
        cols.iter().any(|c| c == "date_source")
    };
    if !has_date_source {
        conn.execute(
            "ALTER TABLE media_items ADD COLUMN date_source TEXT NOT NULL DEFAULT 'mtime'",
            [],
        )?;
    }

    let has_user_taken_at: bool = {
        let mut stmt = conn.prepare("PRAGMA table_info(media_items)")?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?;
        cols.iter().any(|c| c == "user_taken_at")
    };
    if !has_user_taken_at {
        conn.execute("ALTER TABLE media_items ADD COLUMN user_taken_at TEXT", [])?;
    }

    let has_picasa_text: bool = {
        let mut stmt = conn.prepare("PRAGMA table_info(media_items)")?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?;
        cols.iter().any(|c| c == "picasa_text_json")
    };
    if !has_picasa_text {
        conn.execute("ALTER TABLE media_items ADD COLUMN picasa_text_json TEXT", [])?;
    }

    // One-time cleanup of 0-entry ghost Picasa albums imported from db3 folders/people in <=0.1.1
    // (strictly preserves user-created PhotoHaus albums where picasa_uid IS NULL).
    let cleaned_ghosts: Option<String> = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = 'migration_clean_ghost_picasa_albums_v1'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if cleaned_ghosts.is_none() {
        conn.execute(
            "DELETE FROM albums
             WHERE picasa_uid IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM album_items ai WHERE ai.album_id = albums.id)",
            [],
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value) VALUES ('migration_clean_ghost_picasa_albums_v1', '1')",
            [],
        )?;
    }

    // One-time migration: rebuild cached HEIC thumbnails so EXIF orientation (and capture date)
    // preserved by macOS `sips` is baked upright into WebP thumbnails.
    let rebuilt_heic: Option<String> = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = 'migration_rebuild_heic_thumbs_v1'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if rebuilt_heic.is_none() {
        conn.execute(
            "UPDATE media_items
             SET thumb_status = 'pending', width = NULL, height = NULL
             WHERE LOWER(filename) LIKE '%.heic' OR LOWER(filename) LIKE '%.heif'",
            [],
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value) VALUES ('migration_rebuild_heic_thumbs_v1', '1')",
            [],
        )?;
    }
    Ok(())
}

/// Checks whether a NAS or local root directory is currently mounted and readable.
/// Returning false guarantees the scanner NEVER deletes catalogued rows when a NAS sleeps.
pub fn is_root_online(path: &Path) -> bool {
    if !path.exists() || !path.is_dir() {
        return false;
    }
    // On macOS, an unmounted SMB mount point under /Volumes can momentarily appear empty.
    // Reading the directory verifies actual mount responsiveness.
    std::fs::read_dir(path).is_ok()
}

pub fn default_app_data_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("PHOTOHAUS_DATA_DIR") {
        if !override_dir.trim().is_empty() {
            return PathBuf::from(override_dir);
        }
    }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PhotoHaus")
}

/// Cross-platform file replacement helper:
/// On Unix, `std::fs::rename` atomically replaces an existing destination;
/// on Windows, `std::fs::rename` fails if the destination exists, so we remove it first.
pub fn replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    if dst.exists() {
        let _ = std::fs::remove_file(dst);
    }
    std::fs::rename(src, dst)
}
