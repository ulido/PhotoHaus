use crate::db::Database;
use crate::media::ffmpeg::{decode_heic_to_jpeg, needs_web_transcode, prune_lru_cache, transcode_for_playback};
use crate::media::scanner::is_heic;
use crate::media::thumbnails::ThumbnailService;
use http::{Response, StatusCode};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

/// Handles custom `photohaus://localhost/<kind>/<media_id>` requests:
/// - `thumb/<id>`: Fast local WebP thumbnail (generated on demand if pending)
/// - `full/<id>`:  Full-resolution photo from NAS (HEIC transparently converted to cached JPEG)
/// - `video/<id>`: HTTP Range (206) streaming from NAS, or cached MP4 transcode for legacy AVI/WMV/MPG/MTS
pub fn handle_protocol_request(
    db: &Arc<Database>,
    thumbs: &Arc<ThumbnailService>,
    request: http::Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let uri_path = request.uri().path().trim_start_matches('/');
    let parts: Vec<&str> = uri_path.split('/').collect();
    if parts.len() < 2 {
        return error_response(StatusCode::BAD_REQUEST, "Invalid photohaus URI");
    }

    let kind = parts[0];
    let Ok(media_id) = parts[1].parse::<i64>() else {
        return error_response(StatusCode::BAD_REQUEST, "Invalid media id");
    };

    match kind {
        "thumb" => serve_thumb(db, thumbs, media_id),
        "full" => serve_full_image(db, thumbs, media_id),
        "video" => {
            let range = request
                .headers()
                .get("range")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            serve_video(db, thumbs, media_id, range.as_deref())
        }
        _ => error_response(StatusCode::NOT_FOUND, "Unknown resource kind"),
    }
}

fn serve_thumb(
    db: &Arc<Database>,
    thumbs: &Arc<ThumbnailService>,
    media_id: i64,
) -> Response<Vec<u8>> {
    let path = match thumbs.ensure_thumbnail(db, media_id) {
        Ok(p) => p,
        Err(e) => return error_response(StatusCode::NOT_FOUND, &e.to_string()),
    };
    match std::fs::read(&path) {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "image/webp")
            .header("Cache-Control", "public, max-age=31536000")
            .body(bytes)
            .unwrap(),
        Err(e) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

fn serve_full_image(
    db: &Arc<Database>,
    thumbs: &Arc<ThumbnailService>,
    media_id: i64,
) -> Response<Vec<u8>> {
    let item = match db.get_media_by_id(media_id) {
        Ok(i) => i,
        Err(e) => return error_response(StatusCode::NOT_FOUND, &e.to_string()),
    };
    let abs = item.absolute_path();
    if !abs.exists() {
        return error_response(StatusCode::SERVICE_UNAVAILABLE, "NAS nicht verbunden");
    }

    let (serve_path, mime) = if is_heic(&abs) {
        let preview = thumbs.heic_preview_path(media_id);
        if !preview.exists() {
            if let Err(e) = decode_heic_to_jpeg(&abs, &preview, None) {
                return error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
            }
            prune_lru_cache(preview.parent(), 512 * 1024 * 1024); // 512 MB cap
        }
        (preview, "image/jpeg")
    } else {
        (abs.clone(), guess_mime(&abs))
    };

    match std::fs::read(&serve_path) {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", mime)
            .header("Cache-Control", "private, max-age=3600")
            .body(bytes)
            .unwrap(),
        Err(e) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

fn serve_video(
    db: &Arc<Database>,
    thumbs: &Arc<ThumbnailService>,
    media_id: i64,
    range_header: Option<&str>,
) -> Response<Vec<u8>> {
    let item = match db.get_media_by_id(media_id) {
        Ok(i) => i,
        Err(e) => return error_response(StatusCode::NOT_FOUND, &e.to_string()),
    };
    let abs = item.absolute_path();
    if !abs.exists() {
        return error_response(StatusCode::SERVICE_UNAVAILABLE, "NAS nicht verbunden");
    }

    let (video_path, mime) = if needs_web_transcode(&abs) {
        let cached = thumbs.video_transcode_path(media_id);
        if let Err(e) = transcode_for_playback(&abs, &cached) {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
        }
        (cached, "video/mp4")
    } else {
        (abs.clone(), guess_mime(&abs))
    };

    let Ok(mut file) = File::open(&video_path) else {
        return error_response(StatusCode::NOT_FOUND, "Video nicht lesbar");
    };
    let Ok(meta) = file.metadata() else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "Video-Metadaten fehlerhaft");
    };
    let total_len = meta.len();

    // Parse Range header e.g. "bytes=0-1048575"
    if let Some(range) = range_header.and_then(|h| h.strip_prefix("bytes=")) {
        let (start_str, end_str) = range.split_once('-').unwrap_or((range, ""));
        let start = start_str.parse::<u64>().unwrap_or(0).min(total_len.saturating_sub(1));
        // Cap chunk size to 4 MB per range request for snappy seeking over SMB
        let max_chunk = 4 * 1024 * 1024u64;
        let requested_end = end_str
            .parse::<u64>()
            .ok()
            .unwrap_or_else(|| (start + max_chunk - 1).min(total_len.saturating_sub(1)));
        let end = requested_end
            .min(start + max_chunk - 1)
            .min(total_len.saturating_sub(1));

        let len = (end - start + 1) as usize;
        let mut buf = vec![0u8; len];
        if file.seek(SeekFrom::Start(start)).is_err() || file.read_exact(&mut buf).is_err() {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "Video-Lesefehler");
        }

        return Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header("Content-Type", mime)
            .header("Accept-Ranges", "bytes")
            .header("Content-Range", format!("bytes {start}-{end}/{total_len}"))
            .header("Content-Length", len.to_string())
            .body(buf)
            .unwrap();
    }

    // Full initial read (capped or full for small videos)
    let mut buf = Vec::new();
    if file.read_to_end(&mut buf).is_err() {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "Video-Lesefehler");
    }
    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", mime)
        .header("Accept-Ranges", "bytes")
        .header("Content-Length", buf.len().to_string())
        .body(buf)
        .unwrap()
}

fn guess_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        _ => "application/octet-stream",
    }
}

fn error_response(status: StatusCode, msg: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Content-Type", "text/plain; charset=utf-8")
        .body(msg.as_bytes().to_vec())
        .unwrap()
}
