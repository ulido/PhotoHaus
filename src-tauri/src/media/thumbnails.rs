use crate::db::media::MediaItemDto;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::media::ffmpeg::{decode_heic_to_jpeg, extract_video_poster, probe_video};
use crate::media::scanner::{format_mtime_local, is_heic, read_exif_metadata};
use crate::picasa::cxf_parser::ParsedCxf;
use image::imageops::FilterType;
use image::DynamicImage;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

const THUMB_MAX_EDGE: u32 = 420;

pub struct ThumbnailService {
    thumbs_dir: PathBuf,
    preview_dir: PathBuf,
    video_cache_dir: PathBuf,
    queue: Arc<(Mutex<VecDeque<i64>>, Condvar)>,
    date_queue: Arc<(Mutex<VecDeque<i64>>, Condvar)>,
}

impl ThumbnailService {
    pub fn new(app_data_dir: &Path) -> Self {
        let thumbs_dir = app_data_dir.join("thumbs");
        let preview_dir = app_data_dir.join("previews");
        let video_cache_dir = app_data_dir.join("video_cache");
        let _ = std::fs::create_dir_all(&thumbs_dir);
        let _ = std::fs::create_dir_all(&preview_dir);
        let _ = std::fs::create_dir_all(&video_cache_dir);

        Self {
            thumbs_dir,
            preview_dir,
            video_cache_dir,
            queue: Arc::new((Mutex::new(VecDeque::new()), Condvar::new())),
            date_queue: Arc::new((Mutex::new(VecDeque::new()), Condvar::new())),
        }
    }

    pub fn thumb_path(&self, media_id: i64) -> PathBuf {
        let shard = format!("{:02x}", (media_id as u64) & 0xff);
        self.thumbs_dir.join(shard).join(format!("{media_id}.webp"))
    }

    pub fn heic_preview_path(&self, media_id: i64) -> PathBuf {
        self.preview_dir.join(format!("heic_{media_id}.jpg"))
    }

    pub fn video_transcode_path(&self, media_id: i64) -> PathBuf {
        self.video_cache_dir.join(format!("vid_{media_id}.mp4"))
    }

    pub fn invalidate_thumb(&self, media_id: i64) {
        let p = self.thumb_path(media_id);
        let _ = std::fs::remove_file(p);
    }

    /// Pushes currently visible media IDs to the front of the thumbnail queue
    /// so open albums become crisp within seconds even on a 2 TB NAS.
    pub fn prioritize(&self, media_ids: &[i64]) {
        if let Ok(mut q) = self.queue.0.lock() {
            for &id in media_ids.iter().rev() {
                if !q.contains(&id) {
                    q.push_front(id);
                }
            }
            self.queue.1.notify_all();
        }
    }

    /// Pushes currently visible media IDs to the front of the lightweight capture-date
    /// backfill queue so opened folders/albums immediately replace `file_mtime` with real EXIF/video dates.
    pub fn prioritize_dates(&self, media_ids: &[i64]) {
        if let Ok(mut q) = self.date_queue.0.lock() {
            for &id in media_ids.iter().rev() {
                if !q.contains(&id) {
                    q.push_front(id);
                }
            }
            self.date_queue.1.notify_all();
        }
    }

    /// Backfills real EXIF / video / CXF capture timestamps for a single media item
    /// (reads only file headers — never decodes pixels, never modifies original files).
    /// Returns `Ok(true)` if `taken_at` was updated from embedded metadata.
    pub fn backfill_capture_date(&self, db: &Database, media_id: i64) -> AppResult<bool> {
        let Some((root_path, rel_path, media_type, file_mtime, date_source, cxf_json)) =
            db.get_date_backfill_row(media_id)?
        else {
            return Ok(false);
        };
        if date_source != "mtime" {
            return Ok(false);
        }

        let abs_buf = PathBuf::from(&root_path).join(&rel_path);
        let path = abs_buf.as_path();
        if !path.exists() {
            // NAS offline -> leave as 'mtime' so we try again when online
            return Ok(false);
        }

        if media_type == "video" {
            let probe = probe_video(path);
            let _ = db.update_media_dimensions(
                media_id,
                probe.width,
                probe.height,
                probe.duration_ms,
            );
            if let Some(ct) = probe.creation_time {
                db.update_media_capture_date(media_id, Some(&ct), "video_meta")?;
                return Ok(true);
            }
            let local_fallback = format_mtime_local(file_mtime);
            db.update_media_capture_date(media_id, local_fallback.as_deref(), "mtime_verified")?;
            return Ok(false);
        }

        let exif_data = read_exif_metadata(path);
        if exif_data.taken_at.is_some() {
            db.update_media_exif(
                media_id,
                exif_data.orientation,
                exif_data.taken_at.as_deref(),
                exif_data.caption.as_deref(),
            )?;
            return Ok(true);
        }

        // For Picasa collages without EXIF, derive date from sibling `.cxf` albumDate
        if media_type == "collage" {
            if let Some(json_str) = cxf_json.as_deref() {
                if let Ok(cxf) = serde_json::from_str::<ParsedCxf>(json_str) {
                    if let Some(date_iso) = cxf.album_date_iso {
                        db.update_media_capture_date(media_id, Some(&date_iso), "cxf")?;
                        return Ok(true);
                    }
                }
            }
        }

        // Genuinely no embedded timestamp -> normalize fallback to local timezone & mark verified
        let local_fallback = format_mtime_local(file_mtime);
        db.update_media_capture_date(media_id, local_fallback.as_deref(), "mtime_verified")?;
        Ok(false)
    }

    /// Polite single background thread that gradually replaces placeholder `file_mtime` timestamps
    /// with true EXIF / video / CXF capture dates (prioritizing opened folders/albums first).
    pub fn start_date_backfill_worker<F>(
        self: &Arc<Self>,
        db: Arc<Database>,
        shutdown: Arc<AtomicBool>,
        mut on_batch_updated: F,
    ) where
        F: FnMut(usize) + Send + 'static,
    {
        let service = Arc::clone(self);
        std::thread::Builder::new()
            .name("photohaus-date-backfill".into())
            .spawn(move || {
                // Short grace period at startup
                for _ in 0..2 {
                    if shutdown.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }

                let mut updated_since_emit = 0usize;
                let mut processed_since_emit = 0usize;

                loop {
                    if shutdown.load(Ordering::Relaxed) {
                        return;
                    }

                    let next_id = {
                        let (lock, cvar) = &*service.date_queue;
                        let mut q = match lock.lock() {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                        if let Some(id) = q.pop_front() {
                            Some(id)
                        } else {
                            drop(q);
                            if let Ok(pending) = db.next_unverified_date_ids(32) {
                                if !pending.is_empty() {
                                    if let Ok(mut q2) = lock.lock() {
                                        let first = pending[0];
                                        for &id in &pending[1..] {
                                            if !q2.contains(&id) {
                                                q2.push_back(id);
                                            }
                                        }
                                        Some(first)
                                    } else {
                                        None
                                    }
                                } else {
                                    if updated_since_emit > 0 {
                                        on_batch_updated(updated_since_emit);
                                        updated_since_emit = 0;
                                        processed_since_emit = 0;
                                    }
                                    if let Ok(q3) = lock.lock() {
                                        let _ = cvar.wait_timeout(
                                            q3,
                                            std::time::Duration::from_secs(10),
                                        );
                                    }
                                    None
                                }
                            } else {
                                std::thread::sleep(std::time::Duration::from_secs(5));
                                None
                            }
                        }
                    };

                    if let Some(media_id) = next_id {
                        if let Ok(updated) = service.backfill_capture_date(&db, media_id) {
                            if updated {
                                updated_since_emit += 1;
                            }
                        }
                        processed_since_emit += 1;
                        if updated_since_emit >= 25 || (updated_since_emit > 0 && processed_since_emit >= 50) {
                            on_batch_updated(updated_since_emit);
                            updated_since_emit = 0;
                            processed_since_emit = 0;
                        }
                    }
                }
            })
            .ok();
    }

    /// Spawns a conservative number of background workers (`min(cpus/2, 4)`)
    /// so the 2016 Intel MacBook Pro stays cool and quiet while building thumbnails.
    pub fn start_workers(self: &Arc<Self>, db: Arc<Database>) {
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        let worker_count = (cpus / 2).clamp(1, 4);

        for worker_idx in 0..worker_count {
            let service = Arc::clone(self);
            let db = Arc::clone(&db);
            std::thread::Builder::new()
                .name(format!("photohaus-thumb-{worker_idx}"))
                .spawn(move || loop {
                    let next_id = {
                        let (lock, cvar) = &*service.queue;
                        let mut q = match lock.lock() {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                        if let Some(id) = q.pop_front() {
                            Some(id)
                        } else {
                            // Check DB for pending catch-up items when priority queue is empty
                            drop(q);
                            if let Ok(pending) = db.next_pending_thumb_ids(16) {
                                if !pending.is_empty() {
                                    if let Ok(mut q2) = lock.lock() {
                                        let first = pending[0];
                                        for &id in &pending[1..] {
                                            if !q2.contains(&id) {
                                                q2.push_back(id);
                                            }
                                        }
                                        cvar.notify_all();
                                        Some(first)
                                    } else {
                                        None
                                    }
                                } else {
                                    if let Ok(q3) = lock.lock() {
                                        let _ = cvar.wait_timeout(
                                            q3,
                                            std::time::Duration::from_secs(5),
                                        );
                                    }
                                    None
                                }
                            } else {
                                std::thread::sleep(std::time::Duration::from_secs(3));
                                None
                            }
                        }
                    };

                    if let Some(media_id) = next_id {
                        let _ = service.ensure_thumbnail(&db, media_id);
                    }
                })
                .ok();
        }
    }

    /// Generates and caches a WebP thumbnail if not already cached on disk.
    /// Strictly read-only on the NAS original file!
    pub fn ensure_thumbnail(&self, db: &Database, media_id: i64) -> AppResult<PathBuf> {
        let dest = self.thumb_path(media_id);
        let item = db.get_media_by_id(media_id)?;

        if item.thumb_status == "ready" && dest.exists() {
            return Ok(dest);
        }

        let src_path = item.absolute_path();
        if !src_path.exists() {
            // If cached thumbnail exists from earlier, keep serving it offline!
            if dest.exists() {
                return Ok(dest);
            }
            return Err(AppError::RootOffline(src_path.to_string_lossy().to_string()));
        }

        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }

        match self.generate_thumb_for_item(db, &item, &src_path, &dest) {
            Ok(()) => {
                let _ = db.set_thumb_status(media_id, "ready");
                Ok(dest)
            }
            Err(e) => {
                let _ = db.set_thumb_status(media_id, "failed");
                Err(e)
            }
        }
    }

    fn generate_thumb_for_item(
        &self,
        db: &Database,
        item: &MediaItemDto,
        src_path: &Path,
        dest_webp: &Path,
    ) -> AppResult<()> {
        let mut img: DynamicImage = if item.media_type == "video" {
            let probe = probe_video(src_path);
            let _ = db.update_media_dimensions(
                item.id,
                probe.width,
                probe.height,
                probe.duration_ms,
            );
            if let Some(ct) = probe.creation_time {
                let _ = db.update_media_capture_date(item.id, Some(&ct), "video_meta");
            }
            let tmp_jpg = dest_webp.with_extension("poster.jpg");
            extract_video_poster(src_path, &tmp_jpg)?;
            let loaded = image::open(&tmp_jpg)
                .map_err(|e| AppError::Image(format!("Video-Frame lesen: {e}")))?;
            let _ = std::fs::remove_file(&tmp_jpg);
            loaded
        } else if is_heic(src_path) {
            let tmp_jpg = dest_webp.with_extension("heic.jpg");
            decode_heic_to_jpeg(src_path, &tmp_jpg, Some(THUMB_MAX_EDGE * 2))?;

            // macOS `sips` preserves unrotated pixels + EXIF Orientation tag in the output JPEG
            // (whereas ffmpeg auto-rotates pixels and resets Orientation to 1). Reading EXIF from
            // `tmp_jpg` gives the exact remaining orientation needed without ever double-rotating!
            let tmp_exif = read_exif_metadata(&tmp_jpg);
            let src_exif = if tmp_exif.taken_at.is_none() || tmp_exif.orientation == 1 {
                read_exif_metadata(src_path)
            } else {
                tmp_exif.clone()
            };

            let loaded = image::open(&tmp_jpg)
                .map_err(|e| AppError::Image(format!("HEIC-Vorschau lesen: {e}")))?;
            let _ = std::fs::remove_file(&tmp_jpg);

            let oriented = apply_exif_orientation(loaded, tmp_exif.orientation);

            if item.width.is_none() || item.height.is_none() {
                let _ = db.update_media_exif(
                    item.id,
                    if tmp_exif.orientation != 1 {
                        tmp_exif.orientation
                    } else {
                        src_exif.orientation
                    },
                    tmp_exif.taken_at.as_deref().or(src_exif.taken_at.as_deref()),
                    tmp_exif.caption.as_deref().or(src_exif.caption.as_deref()),
                );
                let _ = db.update_media_dimensions(
                    item.id,
                    Some(oriented.width() as i64),
                    Some(oriented.height() as i64),
                    None,
                );
            }
            oriented
        } else {
            // Read EXIF lazily on first thumbnail open (avoids 90k SMB file opens during initial scan)
            let exif_orientation = if item.width.is_none() || item.height.is_none() {
                let exif_data = read_exif_metadata(src_path);
                let _ = db.update_media_exif(
                    item.id,
                    exif_data.orientation,
                    exif_data.taken_at.as_deref(),
                    exif_data.caption.as_deref(),
                );
                exif_data.orientation
            } else {
                item.exif_orientation
            };

            let loaded = image::open(src_path)
                .map_err(|e| AppError::Image(format!("Bild öffnen {}: {e}", item.filename)))?;
            if item.width.is_none() || item.height.is_none() {
                let _ = db.update_media_dimensions(
                    item.id,
                    Some(loaded.width() as i64),
                    Some(loaded.height() as i64),
                    None,
                );
            }
            // Apply EXIF orientation for standard photos (sips already applies EXIF for HEIC)
            apply_exif_orientation(loaded, exif_orientation)
        };

        // Apply non-destructive Picasa / user rotation
        img = apply_user_rotation(img, item.user_rotation);

        let thumb = img.resize(THUMB_MAX_EDGE, THUMB_MAX_EDGE, FilterType::Triangle);
        let tmp_out = dest_webp.with_extension("webp.tmp");
        thumb
            .save_with_format(&tmp_out, image::ImageFormat::WebP)
            .map_err(|e| AppError::Image(format!("WebP speichern: {e}")))?;
        crate::db::replace_file(&tmp_out, dest_webp)?;
        Ok(())
    }
}

pub fn apply_exif_orientation(img: DynamicImage, orientation: i32) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

pub fn apply_user_rotation(img: DynamicImage, degrees: i32) -> DynamicImage {
    match degrees.rem_euclid(360) {
        90 => img.rotate90(),
        180 => img.rotate180(),
        270 => img.rotate270(),
        _ => img,
    }
}
