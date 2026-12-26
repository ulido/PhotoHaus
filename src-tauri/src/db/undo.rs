use crate::db::Database;
use crate::error::AppResult;
use chrono::Utc;
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};

const MAX_UNDO_ENTRIES: i64 = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum UndoPayload {
    AlbumOrder { album_id: i64, media_ids: Vec<i64> },
    MediaRotation { media_id: i64, rotation: i32 },
    MediaCaption { media_id: i64, caption: String },
    MediaDate { media_id: i64, user_taken_at: Option<String> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoState {
    pub can_undo: bool,
    pub label_de: Option<String>,
    pub label_en: Option<String>,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoResult {
    pub undone: bool,
    pub action_type: Option<String>,
    pub affected_album_id: Option<i64>,
    pub affected_media_id: Option<i64>,
    pub label_de: Option<String>,
    pub label_en: Option<String>,
}

pub fn record_undo_in_tx(
    tx: &Transaction<'_>,
    action_type: &str,
    label_de: &str,
    label_en: &str,
    before: &UndoPayload,
    after: &UndoPayload,
) -> AppResult<()> {
    let before_json = serde_json::to_string(before)?;
    let after_json = serde_json::to_string(after)?;
    let now = Utc::now().to_rfc3339();

    tx.execute(
        "INSERT INTO undo_log (action_type, label_de, label_en, before_json, after_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![action_type, label_de, label_en, before_json, after_json, now],
    )?;

    // Keep only the latest MAX_UNDO_ENTRIES entries
    tx.execute(
        "DELETE FROM undo_log WHERE id NOT IN (SELECT id FROM undo_log ORDER BY id DESC LIMIT ?1)",
        params![MAX_UNDO_ENTRIES],
    )?;

    Ok(())
}

impl Database {
    pub fn get_undo_state(&self) -> AppResult<UndoState> {
        self.with_conn(|conn| {
            let count: i64 =
                conn.query_row("SELECT COUNT(*) FROM undo_log", [], |r| r.get(0))?;
            let latest: Option<(String, String)> = conn
                .query_row(
                    "SELECT label_de, label_en FROM undo_log ORDER BY id DESC LIMIT 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            Ok(UndoState {
                can_undo: count > 0,
                label_de: latest.as_ref().map(|(de, _)| de.clone()),
                label_en: latest.map(|(_, en)| en),
                count,
            })
        })
    }

    pub fn undo_last_action(&self) -> AppResult<UndoResult> {
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let row: Option<(i64, String, String, String, String)> = tx
                .query_row(
                    "SELECT id, action_type, label_de, label_en, before_json
                     FROM undo_log ORDER BY id DESC LIMIT 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()?;

            let Some((undo_id, action_type, label_de, label_en, before_json)) = row else {
                return Ok(UndoResult {
                    undone: false,
                    action_type: None,
                    affected_album_id: None,
                    affected_media_id: None,
                    label_de: None,
                    label_en: None,
                });
            };

            let payload: UndoPayload = serde_json::from_str(&before_json)?;
            let mut affected_album_id = None;
            let mut affected_media_id = None;

            match payload {
                UndoPayload::AlbumOrder {
                    album_id,
                    media_ids,
                } => {
                    affected_album_id = Some(album_id);
                    tx.execute("DELETE FROM album_items WHERE album_id = ?1", params![album_id])?;
                    let mut stmt = tx.prepare(
                        "INSERT OR IGNORE INTO album_items (album_id, media_id, position, added_at)
                         VALUES (?1, ?2, ?3, ?4)",
                    )?;
                    for (pos, mid) in media_ids.iter().enumerate() {
                        stmt.execute(params![album_id, mid, pos as i64, now])?;
                    }
                    tx.execute(
                        "UPDATE albums SET updated_at = ?1 WHERE id = ?2",
                        params![now, album_id],
                    )?;
                }
                UndoPayload::MediaRotation { media_id, rotation } => {
                    affected_media_id = Some(media_id);
                    tx.execute(
                        "UPDATE media_items SET user_rotation = ?1, thumb_status = 'pending' WHERE id = ?2",
                        params![rotation, media_id],
                    )?;
                }
                UndoPayload::MediaCaption { media_id, caption } => {
                    affected_media_id = Some(media_id);
                    tx.execute(
                        "UPDATE media_items SET caption = ?1 WHERE id = ?2",
                        params![caption, media_id],
                    )?;
                }
                UndoPayload::MediaDate {
                    media_id,
                    user_taken_at,
                } => {
                    affected_media_id = Some(media_id);
                    tx.execute(
                        "UPDATE media_items SET user_taken_at = ?1 WHERE id = ?2",
                        params![user_taken_at, media_id],
                    )?;
                }
            }

            tx.execute("DELETE FROM undo_log WHERE id = ?1", params![undo_id])?;
            tx.commit()?;

            Ok(UndoResult {
                undone: true,
                action_type: Some(action_type),
                affected_album_id,
                affected_media_id,
                label_de: Some(label_de),
                label_en: Some(label_en),
            })
        })
    }
}
