use crate::db::albums::AlbumSummary;
use crate::db::undo::{record_undo_in_tx, UndoPayload};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::picasa::PicasaTextOverlay;
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaItemDto {
    pub id: i64,
    pub root_id: i64,
    pub folder_id: i64,
    pub rel_path: String,
    pub filename: String,
    pub media_type: String,
    pub file_size: i64,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub taken_at: Option<String>,
    pub user_taken_at: Option<String>,
    pub exif_orientation: i32,
    pub user_rotation: i32,
    pub caption: String,
    pub thumb_status: String,
    pub missing_on_disk: bool,
    pub root_path: String,
    pub folder_name: String,
    pub picasa_text_overlays: Vec<PicasaTextOverlay>,
    pub position: Option<i64>,
}

impl MediaItemDto {
    pub fn absolute_path(&self) -> PathBuf {
        PathBuf::from(&self.root_path).join(&self.rel_path)
    }

    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            root_id: row.get(1)?,
            folder_id: row.get(2)?,
            rel_path: row.get(3)?,
            filename: row.get(4)?,
            media_type: row.get(5)?,
            file_size: row.get(6)?,
            width: row.get(7)?,
            height: row.get(8)?,
            duration_ms: row.get(9)?,
            taken_at: row.get(10)?,
            exif_orientation: row.get(11)?,
            user_rotation: row.get(12)?,
            caption: row.get(13)?,
            thumb_status: row.get(14)?,
            missing_on_disk: row.get::<_, i32>(15)? != 0,
            root_path: row.get(16)?,
            folder_name: row.get(17)?,
            user_taken_at: row.get(18)?,
            picasa_text_overlays: row
                .get::<_, Option<String>>(19)?
                .and_then(|s| serde_json::from_str::<Vec<PicasaTextOverlay>>(&s).ok())
                .unwrap_or_default(),
            position: None,
        })
    }

    pub fn from_row_with_position(row: &Row<'_>) -> rusqlite::Result<Self> {
        let mut item = Self::from_row(row)?;
        item.position = Some(row.get(20)?);
        Ok(item)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderNode {
    pub id: i64,
    pub root_id: i64,
    pub parent_id: Option<i64>,
    pub rel_path: String,
    pub name: String,
    pub direct_count: i64,
    pub pinned: bool,
    pub newest_taken_at: Option<String>,
    pub cover_media_id: Option<i64>,
    pub cover_rotation: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStats {
    pub total_items: i64,
    pub photo_count: i64,
    pub video_count: i64,
    pub collage_count: i64,
    pub album_count: i64,
    pub pending_thumbs: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub albums: Vec<AlbumSummary>,
    pub folders: Vec<FolderNode>,
    pub media: Vec<MediaItemDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineMonthBucket {
    pub year: String,
    pub month: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DateRangeResult {
    pub items: Vec<MediaItemDto>,
    pub total_count: i64,
    pub truncated: bool,
}

const BASE_MEDIA_SELECT: &str = r#"
SELECT
    m.id, m.root_id, m.folder_id, m.rel_path, m.filename, m.media_type,
    m.file_size, m.width, m.height, m.duration_ms, COALESCE(m.user_taken_at, m.taken_at) AS effective_taken_at,
    m.exif_orientation, m.user_rotation, m.caption, m.thumb_status,
    m.missing_on_disk, r.path, f.name, m.user_taken_at, m.picasa_text_json
FROM media_items m
JOIN library_roots r ON r.id = m.root_id
JOIN folders f ON f.id = m.folder_id
"#;

impl Database {
    pub fn get_library_stats(&self) -> AppResult<LibraryStats> {
        self.with_conn(|conn| {
            let total_items: i64 =
                conn.query_row("SELECT COUNT(*) FROM media_items", [], |r| r.get(0))?;
            let photo_count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM media_items WHERE media_type = 'photo'",
                [],
                |r| r.get(0),
            )?;
            let video_count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM media_items WHERE media_type = 'video'",
                [],
                |r| r.get(0),
            )?;
            let collage_count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM media_items WHERE media_type = 'collage'",
                [],
                |r| r.get(0),
            )?;
            let album_count: i64 =
                conn.query_row("SELECT COUNT(*) FROM albums", [], |r| r.get(0))?;
            let pending_thumbs: i64 = conn.query_row(
                "SELECT COUNT(*) FROM media_items WHERE thumb_status = 'pending'",
                [],
                |r| r.get(0),
            )?;
            Ok(LibraryStats {
                total_items,
                photo_count,
                video_count,
                collage_count,
                album_count,
                pending_thumbs,
            })
        })
    }

    pub fn get_folder_tree(&self) -> AppResult<Vec<FolderNode>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT
                    f.id,
                    f.root_id,
                    f.parent_id,
                    f.rel_path,
                    f.name,
                    COUNT(m.id) AS direct_count,
                    f.pinned,
                    MAX(COALESCE(m.user_taken_at, m.taken_at)) AS newest_taken_at,
                    (
                        SELECT m2.id
                        FROM media_items m2
                        WHERE m2.folder_id = f.id
                        ORDER BY COALESCE(m2.user_taken_at, m2.taken_at, '') DESC, m2.id DESC
                        LIMIT 1
                    ) AS cover_media_id
                FROM folders f
                LEFT JOIN media_items m ON m.folder_id = f.id
                GROUP BY f.id
                ORDER BY f.root_id ASC, f.rel_path ASC
                "#,
            )?;
            let mut rows = stmt
                .query_map([], |row| {
                    Ok(FolderNode {
                        id: row.get(0)?,
                        root_id: row.get(1)?,
                        parent_id: row.get(2)?,
                        rel_path: row.get(3)?,
                        name: row.get(4)?,
                        direct_count: row.get(5)?,
                        pinned: row.get::<_, i32>(6)? != 0,
                        newest_taken_at: row.get(7)?,
                        cover_media_id: row.get(8)?,
                        cover_rotation: 0,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;

            let mut rot_stmt =
                conn.prepare("SELECT user_rotation FROM media_items WHERE id = ?1")?;
            for f in &mut rows {
                if let Some(cid) = f.cover_media_id {
                    f.cover_rotation = rot_stmt
                        .query_row(params![cid], |r| r.get(0))
                        .optional()?
                        .unwrap_or(0);
                }
            }
            Ok(rows)
        })
    }

    pub fn toggle_folder_pin(&self, folder_id: i64) -> AppResult<bool> {
        self.with_conn(|conn| {
            let cur: Option<i32> = conn
                .query_row(
                    "SELECT pinned FROM folders WHERE id = ?1",
                    params![folder_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(val) = cur else {
                return Err(AppError::NotFound(format!("Ordner {folder_id}")));
            };
            let next = if val == 0 { 1 } else { 0 };
            conn.execute(
                "UPDATE folders SET pinned = ?1 WHERE id = ?2",
                params![next, folder_id],
            )?;
            Ok(next != 0)
        })
    }

    pub fn get_folder_items(
        &self,
        folder_id: i64,
        media_filter: Option<&str>,
        sort: Option<&str>,
    ) -> AppResult<Vec<MediaItemDto>> {
        self.with_conn(|conn| {
            let (where_filter, filter_param): (&str, Option<&str>) = match media_filter {
                Some("video") => (" AND m.media_type = ?2", Some("video")),
                Some("collage") => (" AND m.media_type = ?2", Some("collage")),
                _ => ("", None),
            };
            let order_sql = match sort {
                Some("oldest") => "COALESCE(m.user_taken_at, m.taken_at, '') ASC, LOWER(m.filename) ASC",
                _ => "COALESCE(m.user_taken_at, m.taken_at, '') DESC, LOWER(m.filename) DESC",
            };
            let sql = format!(
                "{BASE_MEDIA_SELECT} WHERE m.folder_id = ?1 {where_filter} ORDER BY {order_sql}"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = if let Some(ft) = filter_param {
                stmt.query_map(params![folder_id, ft], MediaItemDto::from_row)?
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                stmt.query_map(params![folder_id], MediaItemDto::from_row)?
                    .collect::<Result<Vec<_>, _>>()?
            };
            Ok(rows)
        })
    }

    pub fn list_media_by_type(&self, media_type: Option<&str>) -> AppResult<Vec<MediaItemDto>> {
        self.with_conn(|conn| {
            let sql = match media_type {
                Some(_) => format!(
                    "{BASE_MEDIA_SELECT} WHERE m.media_type = ?1 ORDER BY COALESCE(m.user_taken_at, m.taken_at, '') DESC, LOWER(m.filename) ASC LIMIT 5000"
                ),
                None => format!(
                    "{BASE_MEDIA_SELECT} ORDER BY COALESCE(m.user_taken_at, m.taken_at, '') DESC, LOWER(m.filename) ASC LIMIT 5000"
                ),
            };
            let mut stmt = conn.prepare(&sql)?;
            let rows = if let Some(mt) = media_type {
                stmt.query_map(params![mt], MediaItemDto::from_row)?
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                stmt.query_map([], MediaItemDto::from_row)?
                    .collect::<Result<Vec<_>, _>>()?
            };
            Ok(rows)
        })
    }

    /// Fast, non-correlated search designed for 90,000+ item libraries:
    /// 1. Pre-matches small `albums` and `folders` tables first (<1ms).
    /// 2. Avoids per-row correlated EXISTS subqueries across 90,000 media rows.
    /// 3. Caps results at 500 newest matches to keep UI/IPC instantaneous.
    pub fn search_media(
        &self,
        query: &str,
        media_filter: Option<&str>,
    ) -> AppResult<Vec<MediaItemDto>> {
        let q = query.trim();
        if q.is_empty() {
            return self.list_media_by_type(media_filter);
        }
        let like = format!("%{}%", q.to_lowercase());
        self.with_conn(|conn| {
            // 1. Pre-match albums (typically hundreds of rows -> sub-millisecond)
            let matched_album_ids: Vec<i64> = {
                let mut stmt = conn.prepare(
                    "SELECT id FROM albums
                     WHERE LOWER(name) LIKE ?1
                        OR LOWER(description) LIKE ?1
                        OR LOWER(COALESCE(album_date_display, '')) LIKE ?1",
                )?;
                let ids = stmt
                    .query_map(params![like], |r| r.get(0))?
                    .collect::<Result<Vec<i64>, _>>()?;
                ids
            };

            // 2. Pre-match folders (typically hundreds of rows -> sub-millisecond)
            let matched_folder_ids: Vec<i64> = {
                let mut stmt = conn.prepare(
                    "SELECT id FROM folders
                     WHERE LOWER(name) LIKE ?1 OR LOWER(rel_path) LIKE ?1",
                )?;
                let ids = stmt
                    .query_map(params![like], |r| r.get(0))?
                    .collect::<Result<Vec<i64>, _>>()?;
                ids
            };

            let filter_sql = match media_filter {
                Some("video") => " AND m.media_type = 'video'",
                Some("collage") => " AND m.media_type = 'collage'",
                _ => "",
            };

            // Build fast IN-clauses for pre-matched folders & albums (no per-row correlated subquery!)
            let mut or_clauses = vec![
                "LOWER(m.filename) LIKE ?1".to_string(),
                "LOWER(m.caption) LIKE ?1".to_string(),
                "LOWER(COALESCE(m.user_taken_at, m.taken_at, '')) LIKE ?1".to_string(),
                "LOWER(COALESCE(m.picasa_text_json, '')) LIKE ?1".to_string(),
            ];

            if !matched_folder_ids.is_empty() {
                let folder_csv = matched_folder_ids
                    .iter()
                    .map(|id| id.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                or_clauses.push(format!("m.folder_id IN ({folder_csv})"));
            }

            if !matched_album_ids.is_empty() {
                let album_csv = matched_album_ids
                    .iter()
                    .map(|id| id.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                // Indexed lookup on idx_album_items_order(album_id, position)
                or_clauses.push(format!(
                    "m.id IN (SELECT media_id FROM album_items WHERE album_id IN ({album_csv}))"
                ));
            }

            let where_or = or_clauses.join(" OR ");
            let sql = format!(
                r#"
                {BASE_MEDIA_SELECT}
                WHERE ({where_or})
                {filter_sql}
                ORDER BY COALESCE(m.user_taken_at, m.taken_at, '') DESC, LOWER(m.filename) ASC
                LIMIT 500
                "#
            );

            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt
                .query_map(params![like], MediaItemDto::from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Categorized search returning matching albums, matching folders, and directly matching
    /// photos/videos separately so the UI can present clean, scannable sections.
    pub fn search_all(
        &self,
        query: &str,
        media_filter: Option<&str>,
    ) -> AppResult<SearchResults> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(SearchResults::default());
        }
        let q_lower = q.to_lowercase();
        let like = format!("%{q_lower}%");

        // 1. Matching albums (with cover thumbnails & counts)
        let mut albums: Vec<AlbumSummary> = self
            .list_albums("date_desc")?
            .into_iter()
            .filter(|a| {
                a.name.to_lowercase().contains(&q_lower)
                    || a.description.to_lowercase().contains(&q_lower)
                    || a.album_date_display
                        .as_deref()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(&q_lower)
            })
            .collect();
        albums.truncate(40);

        // 2. Matching folders that actually contain media (newest first)
        let mut folders: Vec<FolderNode> = self
            .get_folder_tree()?
            .into_iter()
            .filter(|f| {
                f.direct_count > 0
                    && (f.name.to_lowercase().contains(&q_lower)
                        || f.rel_path.to_lowercase().contains(&q_lower))
            })
            .collect();
        folders.sort_by(|a, b| {
            b.newest_taken_at
                .as_deref()
                .unwrap_or("")
                .cmp(a.newest_taken_at.as_deref().unwrap_or(""))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        folders.truncate(40);

        // 3. Direct media matches (filename, caption, or effective capture date)
        let filter_sql = match media_filter {
            Some("video") => " AND m.media_type = 'video'",
            Some("collage") => " AND m.media_type = 'collage'",
            _ => "",
        };
        let media = self.with_conn(|conn| {
            let sql = format!(
                r#"
                {BASE_MEDIA_SELECT}
                WHERE (
                    LOWER(m.filename) LIKE ?1
                    OR LOWER(m.caption) LIKE ?1
                    OR LOWER(COALESCE(m.user_taken_at, m.taken_at, '')) LIKE ?1
                    OR LOWER(COALESCE(m.picasa_text_json, '')) LIKE ?1
                )
                {filter_sql}
                ORDER BY COALESCE(m.user_taken_at, m.taken_at, '') DESC, LOWER(m.filename) ASC
                LIMIT 500
                "#
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt
                .query_map(params![like], MediaItemDto::from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })?;

        Ok(SearchResults {
            albums,
            folders,
            media,
        })
    }

    /// Returns per-(year, month) item counts across the entire library for the Zeitraum view.
    pub fn get_timeline_buckets(
        &self,
        media_filter: Option<&str>,
    ) -> AppResult<Vec<TimelineMonthBucket>> {
        let filter_sql = match media_filter {
            Some("video") => " AND media_type = 'video'",
            Some("collage") => " AND media_type = 'collage'",
            _ => "",
        };
        self.with_conn(|conn| {
            let sql = format!(
                r#"
                SELECT
                    substr(COALESCE(user_taken_at, taken_at), 1, 4) AS y,
                    substr(COALESCE(user_taken_at, taken_at), 6, 2) AS mo,
                    COUNT(*) AS cnt
                FROM media_items
                WHERE COALESCE(user_taken_at, taken_at) IS NOT NULL
                  AND length(COALESCE(user_taken_at, taken_at)) >= 7
                  {filter_sql}
                GROUP BY y, mo
                ORDER BY y DESC, mo DESC
                "#
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(TimelineMonthBucket {
                        year: r.get(0)?,
                        month: r.get(1)?,
                        count: r.get(2)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .filter(|b| b.year.len() == 4 && b.year.chars().all(|c| c.is_ascii_digit()))
                .collect();
            Ok(rows)
        })
    }

    /// Lists photos across all folders filtered by an optional inclusive `[date_from, date_to]`
    /// range (`YYYY-MM-DD`), honoring user date overrides and media-type filters.
    pub fn list_media_by_date_range(
        &self,
        date_from: Option<&str>,
        date_to: Option<&str>,
        media_filter: Option<&str>,
        sort: Option<&str>,
        limit: Option<usize>,
    ) -> AppResult<DateRangeResult> {
        let cap = limit.unwrap_or(3000).clamp(1, 10_000) as i64;
        let from_bound = date_from
            .map(|s| s.trim())
            .filter(|s| s.len() >= 4)
            .map(|s| s.to_string());
        let to_bound = date_to
            .map(|s| s.trim())
            .filter(|s| s.len() >= 4)
            .map(|s| {
                if s.len() == 10 {
                    format!("{s}T23:59:59")
                } else {
                    s.to_string()
                }
            });

        let mut clauses: Vec<String> = Vec::new();
        let mut bind_values: Vec<String> = Vec::new();

        if let Some(ref f) = from_bound {
            bind_values.push(f.clone());
            clauses.push(format!(
                "COALESCE(m.user_taken_at, m.taken_at) >= ?{}",
                bind_values.len()
            ));
        }
        if let Some(ref t) = to_bound {
            bind_values.push(t.clone());
            clauses.push(format!(
                "COALESCE(m.user_taken_at, m.taken_at) <= ?{}",
                bind_values.len()
            ));
        }
        match media_filter {
            Some("video") => clauses.push("m.media_type = 'video'".to_string()),
            Some("collage") => clauses.push("m.media_type = 'collage'".to_string()),
            _ => {}
        }

        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let order_sql = match sort {
            Some("oldest") => "COALESCE(m.user_taken_at, m.taken_at, '') ASC, LOWER(m.filename) ASC",
            _ => "COALESCE(m.user_taken_at, m.taken_at, '') DESC, LOWER(m.filename) DESC",
        };

        self.with_conn(|conn| {
            let count_sql = format!("SELECT COUNT(*) FROM media_items m {where_sql}");
            let total_count: i64 = match bind_values.len() {
                0 => conn.query_row(&count_sql, [], |r| r.get(0))?,
                1 => conn.query_row(&count_sql, params![bind_values[0]], |r| r.get(0))?,
                _ => conn.query_row(
                    &count_sql,
                    params![bind_values[0], bind_values[1]],
                    |r| r.get(0),
                )?,
            };

            let items_sql = format!(
                "{BASE_MEDIA_SELECT} {where_sql} ORDER BY {order_sql} LIMIT {cap}"
            );
            let mut stmt = conn.prepare(&items_sql)?;
            let items = match bind_values.len() {
                0 => stmt
                    .query_map([], MediaItemDto::from_row)?
                    .collect::<Result<Vec<_>, _>>()?,
                1 => stmt
                    .query_map(params![bind_values[0]], MediaItemDto::from_row)?
                    .collect::<Result<Vec<_>, _>>()?,
                _ => stmt
                    .query_map(
                        params![bind_values[0], bind_values[1]],
                        MediaItemDto::from_row,
                    )?
                    .collect::<Result<Vec<_>, _>>()?,
            };
            let truncated = (items.len() as i64) < total_count;
            Ok(DateRangeResult {
                items,
                total_count,
                truncated,
            })
        })
    }

    pub fn get_media_by_id(&self, media_id: i64) -> AppResult<MediaItemDto> {
        self.with_conn(|conn| {
            let sql = format!("{BASE_MEDIA_SELECT} WHERE m.id = ?1");
            conn.query_row(&sql, params![media_id], MediaItemDto::from_row)
                .optional()?
                .ok_or_else(|| AppError::NotFound(format!("Medium {media_id}")))
        })
    }

    /// Non-destructively rotates a media item in SQLite only (original file is NEVER modified).
    pub fn rotate_media(&self, media_id: i64, delta_degrees: i32) -> AppResult<i32> {
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let (filename, old_rot): (String, i32) = tx
                .query_row(
                    "SELECT filename, user_rotation FROM media_items WHERE id = ?1",
                    params![media_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .ok_or_else(|| AppError::NotFound(format!("Medium {media_id}")))?;

            let new_rot = (old_rot + delta_degrees).rem_euclid(360);
            let snapped = match new_rot {
                45..=134 => 90,
                135..=224 => 180,
                225..=314 => 270,
                _ => 0,
            };

            tx.execute(
                "UPDATE media_items SET user_rotation = ?1, thumb_status = 'pending' WHERE id = ?2",
                params![snapped, media_id],
            )?;

            record_undo_in_tx(
                &tx,
                "rotate_media",
                &format!("„{filename}“ gedreht"),
                &format!("Rotated \"{filename}\""),
                &UndoPayload::MediaRotation {
                    media_id,
                    rotation: old_rot,
                },
                &UndoPayload::MediaRotation {
                    media_id,
                    rotation: snapped,
                },
            )?;

            tx.commit()?;
            Ok(snapped)
        })
    }

    /// Updates caption in SQLite only (original file is NEVER modified).
    pub fn update_caption(&self, media_id: i64, caption: &str) -> AppResult<()> {
        let trimmed = caption.trim().to_string();
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let (filename, old_caption): (String, String) = tx
                .query_row(
                    "SELECT filename, caption FROM media_items WHERE id = ?1",
                    params![media_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .ok_or_else(|| AppError::NotFound(format!("Medium {media_id}")))?;

            if old_caption == trimmed {
                return Ok(());
            }

            tx.execute(
                "UPDATE media_items SET caption = ?1 WHERE id = ?2",
                params![trimmed, media_id],
            )?;

            record_undo_in_tx(
                &tx,
                "edit_caption",
                &format!("Beschreibung von „{filename}“"),
                &format!("Caption of \"{filename}\""),
                &UndoPayload::MediaCaption {
                    media_id,
                    caption: old_caption,
                },
                &UndoPayload::MediaCaption {
                    media_id,
                    caption: trimmed,
                },
            )?;

            tx.commit()?;
            Ok(())
        })
    }

    /// Stores a non-destructive date/time override in SQLite only (original NAS file is NEVER modified).
    /// Pass `None` (or empty string) to reset back to the original EXIF / file timestamp.
    pub fn update_media_date(
        &self,
        media_id: i64,
        new_user_taken_at: Option<&str>,
    ) -> AppResult<Option<String>> {
        let normalized = new_user_taken_at
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if let Some(ref val) = normalized {
            if val.len() < 10 || !val[0..4].chars().all(|c| c.is_ascii_digit()) {
                return Err(AppError::InvalidInput(format!(
                    "Ungültiges Datumsformat: {val}"
                )));
            }
        }

        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let (filename, old_user_date, orig_taken_at): (String, Option<String>, Option<String>) = tx
                .query_row(
                    "SELECT filename, user_taken_at, taken_at FROM media_items WHERE id = ?1",
                    params![media_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
                .ok_or_else(|| AppError::NotFound(format!("Medium {media_id}")))?;

            if old_user_date == normalized {
                return Ok(normalized.or(orig_taken_at));
            }

            tx.execute(
                "UPDATE media_items SET user_taken_at = ?1 WHERE id = ?2",
                params![normalized, media_id],
            )?;

            record_undo_in_tx(
                &tx,
                "edit_date",
                &format!("Datum von „{filename}“"),
                &format!("Date of \"{filename}\""),
                &UndoPayload::MediaDate {
                    media_id,
                    user_taken_at: old_user_date,
                },
                &UndoPayload::MediaDate {
                    media_id,
                    user_taken_at: normalized.clone(),
                },
            )?;

            tx.commit()?;
            Ok(normalized.or(orig_taken_at))
        })
    }

    pub fn set_thumb_status(&self, media_id: i64, status: &str) -> AppResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE media_items SET thumb_status = ?1 WHERE id = ?2",
                params![status, media_id],
            )?;
            Ok(())
        })
    }

    pub fn update_media_dimensions(
        &self,
        media_id: i64,
        width: Option<i64>,
        height: Option<i64>,
        duration_ms: Option<i64>,
    ) -> AppResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE media_items SET width = COALESCE(?1, width), height = COALESCE(?2, height), duration_ms = COALESCE(?3, duration_ms) WHERE id = ?4",
                params![width, height, duration_ms, media_id],
            )?;
            Ok(())
        })
    }

    pub fn update_media_exif(
        &self,
        media_id: i64,
        orientation: i32,
        taken_at: Option<&str>,
        caption: Option<&str>,
    ) -> AppResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE media_items
                 SET exif_orientation = ?1,
                     taken_at = CASE
                         WHEN date_source = 'user' THEN taken_at
                         WHEN ?2 IS NOT NULL THEN ?2
                         ELSE taken_at
                     END,
                     date_source = CASE
                         WHEN date_source = 'user' THEN 'user'
                         WHEN ?2 IS NOT NULL THEN 'exif'
                         WHEN date_source = 'mtime' THEN 'mtime_verified'
                         ELSE date_source
                     END,
                     caption = CASE WHEN (caption = '' OR caption IS NULL) AND ?3 IS NOT NULL THEN ?3 ELSE caption END
                 WHERE id = ?4",
                params![orientation, taken_at, caption, media_id],
            )?;
            Ok(())
        })
    }

    pub fn update_media_capture_date(
        &self,
        media_id: i64,
        taken_at: Option<&str>,
        new_source: &str,
    ) -> AppResult<bool> {
        self.with_conn(|conn| {
            let changed = conn.execute(
                "UPDATE media_items
                 SET taken_at = CASE
                         WHEN date_source = 'user' THEN taken_at
                         WHEN ?1 IS NOT NULL THEN ?1
                         ELSE taken_at
                     END,
                     date_source = CASE
                         WHEN date_source = 'user' THEN 'user'
                         ELSE ?2
                     END
                 WHERE id = ?3 AND date_source != 'user'",
                params![taken_at, new_source, media_id],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn next_unverified_date_ids(&self, limit: usize) -> AppResult<Vec<i64>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id FROM media_items WHERE date_source = 'mtime' ORDER BY id DESC LIMIT ?1",
            )?;
            let ids = stmt
                .query_map(params![limit as i64], |r| r.get(0))?
                .collect::<Result<Vec<i64>, _>>()?;
            Ok(ids)
        })
    }

    pub fn get_date_backfill_row(
        &self,
        media_id: i64,
    ) -> AppResult<Option<(String, String, String, i64, String, Option<String>)>> {
        self.with_conn(|conn| {
            let row = conn
                .query_row(
                    "SELECT r.path, m.rel_path, m.media_type, m.file_mtime, m.date_source, m.collage_source_json
                     FROM media_items m
                     JOIN library_roots r ON r.id = m.root_id
                     WHERE m.id = ?1",
                    params![media_id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, i64>(3)?,
                            r.get::<_, String>(4)?,
                            r.get::<_, Option<String>>(5)?,
                        ))
                    },
                )
                .optional()?;
            Ok(row)
        })
    }

    pub fn next_pending_thumb_ids(&self, limit: usize) -> AppResult<Vec<i64>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id FROM media_items WHERE thumb_status = 'pending' ORDER BY id ASC LIMIT ?1",
            )?;
            let ids = stmt
                .query_map(params![limit as i64], |r| r.get(0))?
                .collect::<Result<Vec<i64>, _>>()?;
            Ok(ids)
        })
    }

    pub fn get_albums_for_media(&self, media_id: i64) -> AppResult<Vec<i64>> {
        self.with_conn(|conn| {
            let mut stmt =
                conn.prepare("SELECT album_id FROM album_items WHERE media_id = ?1")?;
            let ids = stmt
                .query_map(params![media_id], |r| r.get(0))?
                .collect::<Result<Vec<i64>, _>>()?;
            Ok(ids)
        })
    }
}
