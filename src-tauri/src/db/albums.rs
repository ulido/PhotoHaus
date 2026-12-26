use crate::db::media::MediaItemDto;
use crate::db::undo::{record_undo_in_tx, UndoPayload};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSummary {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub album_date: Option<String>,
    pub album_date_display: Option<String>,
    pub cover_media_id: Option<i64>,
    pub cover_rotation: i32,
    pub item_count: i64,
    pub picasa_uid: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub last_used_at: Option<String>,
}

impl Database {
    pub fn list_albums(&self, sort: &str) -> AppResult<Vec<AlbumSummary>> {
        self.with_conn(|conn| {
            let order_sql = match sort {
                "name_asc" => "LOWER(a.name) ASC, a.id ASC",
                _ => "COALESCE(a.album_date, '0000-00-00') DESC, LOWER(a.name) ASC",
            };
            let sql = format!(
                r#"
                SELECT
                    a.id,
                    a.name,
                    a.description,
                    a.album_date,
                    a.album_date_display,
                    COALESCE(
                        a.cover_media_id,
                        (SELECT ai.media_id FROM album_items ai WHERE ai.album_id = a.id ORDER BY ai.position ASC LIMIT 1)
                    ) AS effective_cover_id,
                    (SELECT COUNT(*) FROM album_items ai WHERE ai.album_id = a.id) AS item_count,
                    a.picasa_uid,
                    a.created_at,
                    a.updated_at,
                    a.last_used_at
                FROM albums a
                ORDER BY {order_sql}
                "#
            );

            let mut stmt = conn.prepare(&sql)?;
            let mut albums = stmt
                .query_map([], |row| {
                    Ok(AlbumSummary {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        description: row.get(2)?,
                        album_date: row.get(3)?,
                        album_date_display: row.get(4)?,
                        cover_media_id: row.get(5)?,
                        cover_rotation: 0,
                        item_count: row.get(6)?,
                        picasa_uid: row.get(7)?,
                        created_at: row.get(8)?,
                        updated_at: row.get(9)?,
                        last_used_at: row.get(10)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;

            for alb in &mut albums {
                if let Some(cid) = alb.cover_media_id {
                    let rot: Option<i32> = conn
                        .query_row(
                            "SELECT user_rotation FROM media_items WHERE id = ?1",
                            params![cid],
                            |r| r.get(0),
                        )
                        .optional()?;
                    alb.cover_rotation = rot.unwrap_or(0);
                }
            }
            Ok(albums)
        })
    }

    pub fn get_album(&self, album_id: i64) -> AppResult<AlbumSummary> {
        let all = self.list_albums("date_desc")?;
        all.into_iter()
            .find(|a| a.id == album_id)
            .ok_or_else(|| AppError::NotFound(format!("Album {album_id}")))
    }

    pub fn create_album(
        &self,
        name: &str,
        description: &str,
        album_date: Option<&str>,
        album_date_display: Option<&str>,
    ) -> AppResult<AlbumSummary> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(AppError::InvalidInput(
                "Albumname darf nicht leer sein".into(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let id = self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO albums (name, description, album_date, album_date_display, created_at, updated_at, last_used_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![trimmed, description.trim(), album_date, album_date_display, now, now, now],
            )?;
            Ok(conn.last_insert_rowid())
        })?;
        self.get_album(id)
    }

    pub fn update_album(
        &self,
        album_id: i64,
        name: &str,
        description: &str,
        album_date: Option<&str>,
        album_date_display: Option<&str>,
    ) -> AppResult<AlbumSummary> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(AppError::InvalidInput(
                "Albumname darf nicht leer sein".into(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let changed = conn.execute(
                "UPDATE albums
                 SET name = ?1, description = ?2, album_date = ?3, album_date_display = ?4, updated_at = ?5
                 WHERE id = ?6",
                params![trimmed, description.trim(), album_date, album_date_display, now, album_id],
            )?;
            if changed == 0 {
                return Err(AppError::NotFound(format!("Album {album_id}")));
            }
            Ok(())
        })?;
        self.get_album(album_id)
    }

    pub fn delete_album(&self, album_id: i64) -> AppResult<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM albums WHERE id = ?1", params![album_id])?;
            Ok(())
        })
    }

    pub fn get_album_items(&self, album_id: i64) -> AppResult<Vec<MediaItemDto>> {
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let _ = conn.execute(
                "UPDATE albums SET last_used_at = ?1 WHERE id = ?2",
                params![now, album_id],
            );
            let mut stmt = conn.prepare(
                r#"
                SELECT
                    m.id, m.root_id, m.folder_id, m.rel_path, m.filename, m.media_type,
                    m.file_size, m.width, m.height, m.duration_ms, COALESCE(m.user_taken_at, m.taken_at) AS effective_taken_at,
                    m.exif_orientation, m.user_rotation, m.caption, m.thumb_status,
                    m.missing_on_disk, r.path, f.name, m.user_taken_at, m.picasa_text_json, ai.position
                FROM album_items ai
                JOIN media_items m ON m.id = ai.media_id
                JOIN library_roots r ON r.id = m.root_id
                JOIN folders f ON f.id = m.folder_id
                WHERE ai.album_id = ?1
                ORDER BY ai.position ASC, m.id ASC
                "#,
            )?;
            let rows = stmt
                .query_map(params![album_id], MediaItemDto::from_row_with_position)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Atomically persists the exact new photo ordering inside an IMMEDIATE transaction
    /// with SQLite synchronous=FULL, guaranteeing durability across abrupt crashes.
    pub fn reorder_album_items(&self, album_id: i64, ordered_media_ids: &[i64]) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

            let album_name: String = tx
                .query_row("SELECT name FROM albums WHERE id = ?1", params![album_id], |r| r.get(0))
                .optional()?
                .ok_or_else(|| AppError::NotFound(format!("Album {album_id}")))?;

            let before_ids: Vec<i64> = {
                let mut stmt = tx.prepare(
                    "SELECT media_id FROM album_items WHERE album_id = ?1 ORDER BY position ASC",
                )?;
                let list = stmt
                    .query_map(params![album_id], |r| r.get(0))?
                    .collect::<Result<Vec<i64>, _>>()?;
                list
            };

            if before_ids == ordered_media_ids {
                return Ok(());
            }

            // Preserve any items not present in ordered_media_ids at the tail as a safety net
            let mut final_order: Vec<i64> = Vec::with_capacity(before_ids.len().max(ordered_media_ids.len()));
            for &mid in ordered_media_ids {
                if before_ids.contains(&mid) && !final_order.contains(&mid) {
                    final_order.push(mid);
                }
            }
            for &mid in &before_ids {
                if !final_order.contains(&mid) {
                    final_order.push(mid);
                }
            }

            // Update positions atomically
            {
                let mut update_stmt = tx.prepare(
                    "UPDATE album_items SET position = ?1 WHERE album_id = ?2 AND media_id = ?3",
                )?;
                for (pos, &media_id) in final_order.iter().enumerate() {
                    update_stmt.execute(params![pos as i64, album_id, media_id])?;
                }
            }

            tx.execute(
                "UPDATE albums SET updated_at = ?1 WHERE id = ?2",
                params![now, album_id],
            )?;

            record_undo_in_tx(
                &tx,
                "reorder_album",
                &format!("Reihenfolge in „{album_name}“"),
                &format!("Reorder in \"{album_name}\""),
                &UndoPayload::AlbumOrder {
                    album_id,
                    media_ids: before_ids,
                },
                &UndoPayload::AlbumOrder {
                    album_id,
                    media_ids: final_order,
                },
            )?;

            tx.commit()?;
            Ok(())
        })
    }

    pub fn add_items_to_album(&self, album_id: i64, media_ids: &[i64]) -> AppResult<usize> {
        if media_ids.is_empty() {
            return Ok(0);
        }
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let album_name: String = tx
                .query_row("SELECT name FROM albums WHERE id = ?1", params![album_id], |r| r.get(0))
                .optional()?
                .ok_or_else(|| AppError::NotFound(format!("Album {album_id}")))?;

            let before_ids: Vec<i64> = {
                let mut stmt = tx.prepare(
                    "SELECT media_id FROM album_items WHERE album_id = ?1 ORDER BY position ASC",
                )?;
                let list = stmt
                    .query_map(params![album_id], |r| r.get(0))?
                    .collect::<Result<Vec<i64>, _>>()?;
                list
            };

            let mut next_pos = before_ids.len() as i64;
            let mut added = 0usize;
            let mut after_ids = before_ids.clone();

            {
                let mut insert_stmt = tx.prepare(
                    "INSERT OR IGNORE INTO album_items (album_id, media_id, position, added_at)
                     VALUES (?1, ?2, ?3, ?4)",
                )?;
                for &mid in media_ids {
                    let inserted = insert_stmt.execute(params![album_id, mid, next_pos, now])?;
                    if inserted > 0 {
                        next_pos += 1;
                        added += 1;
                        after_ids.push(mid);
                    }
                }
            }

            if added > 0 {
                tx.execute(
                    "UPDATE albums SET updated_at = ?1, last_used_at = ?1 WHERE id = ?2",
                    params![now, album_id],
                )?;
                record_undo_in_tx(
                    &tx,
                    "add_to_album",
                    &format!("{added} Foto(s) zu „{album_name}“ hinzugefügt"),
                    &format!("Added {added} item(s) to \"{album_name}\""),
                    &UndoPayload::AlbumOrder {
                        album_id,
                        media_ids: before_ids,
                    },
                    &UndoPayload::AlbumOrder {
                        album_id,
                        media_ids: after_ids,
                    },
                )?;
            }

            tx.commit()?;
            Ok(added)
        })
    }

    pub fn remove_items_from_album(&self, album_id: i64, media_ids: &[i64]) -> AppResult<usize> {
        if media_ids.is_empty() {
            return Ok(0);
        }
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let album_name: String = tx
                .query_row("SELECT name FROM albums WHERE id = ?1", params![album_id], |r| r.get(0))
                .optional()?
                .ok_or_else(|| AppError::NotFound(format!("Album {album_id}")))?;

            let before_ids: Vec<i64> = {
                let mut stmt = tx.prepare(
                    "SELECT media_id FROM album_items WHERE album_id = ?1 ORDER BY position ASC",
                )?;
                let list = stmt
                    .query_map(params![album_id], |r| r.get(0))?
                    .collect::<Result<Vec<i64>, _>>()?;
                list
            };

            let mut removed = 0usize;
            {
                let mut del_stmt = tx.prepare(
                    "DELETE FROM album_items WHERE album_id = ?1 AND media_id = ?2",
                )?;
                for &mid in media_ids {
                    removed += del_stmt.execute(params![album_id, mid])?;
                }
            }

            if removed > 0 {
                let remaining: Vec<i64> = before_ids
                    .iter()
                    .copied()
                    .filter(|id| !media_ids.contains(id))
                    .collect();
                {
                    let mut upd = tx.prepare(
                        "UPDATE album_items SET position = ?1 WHERE album_id = ?2 AND media_id = ?3",
                    )?;
                    for (idx, &mid) in remaining.iter().enumerate() {
                        upd.execute(params![idx as i64, album_id, mid])?;
                    }
                }
                tx.execute(
                    "UPDATE albums SET updated_at = ?1 WHERE id = ?2",
                    params![now, album_id],
                )?;
                record_undo_in_tx(
                    &tx,
                    "remove_from_album",
                    &format!("{removed} Foto(s) aus „{album_name}“ entfernt"),
                    &format!("Removed {removed} item(s) from \"{album_name}\""),
                    &UndoPayload::AlbumOrder {
                        album_id,
                        media_ids: before_ids,
                    },
                    &UndoPayload::AlbumOrder {
                        album_id,
                        media_ids: remaining,
                    },
                )?;
            }

            tx.commit()?;
            Ok(removed)
        })
    }
}
