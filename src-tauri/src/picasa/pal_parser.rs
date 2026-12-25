use crate::error::{AppError, AppResult};
use crate::picasa::{decode_text_lossy, normalize_nfc, normalize_picasa_path, parse_album_date, PicasaAlbumMeta};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::path::Path;

pub fn parse_pal_file(path: &Path) -> AppResult<PicasaAlbumMeta> {
    let bytes = std::fs::read(path)?;
    let content = decode_text_lossy(&bytes);
    let fallback_uid = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    parse_pal_str(&content, &fallback_uid)
}

pub fn parse_pal_str(content: &str, fallback_uid: &str) -> AppResult<PicasaAlbumMeta> {
    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(true);

    let mut album = PicasaAlbumMeta {
        uid: fallback_uid.to_string(),
        ..Default::default()
    };

    let mut in_filename = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_lowercase();
                if tag == "property" {
                    let mut prop_name = String::new();
                    let mut prop_val = String::new();
                    for attr in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(attr.key.as_ref()).to_lowercase();
                        let v = attr
                            .unescape_value()
                            .map(|c| normalize_nfc(&c))
                            .unwrap_or_default();
                        match k.as_str() {
                            "name" => prop_name = v.to_lowercase(),
                            "value" => prop_val = v,
                            _ => {}
                        }
                    }
                    match prop_name.as_str() {
                        "uid" => {
                            if !prop_val.is_empty() {
                                album.uid = prop_val.to_lowercase();
                            }
                        }
                        "name" => {
                            if !prop_val.is_empty() {
                                album.name = prop_val;
                            }
                        }
                        "description" => {
                            if !prop_val.is_empty() {
                                album.description = prop_val;
                            }
                        }
                        "date" => {
                            if !prop_val.is_empty() {
                                album.album_date = parse_album_date(&prop_val);
                                album.album_date_display = album.album_date.clone();
                            }
                        }
                        _ => {}
                    }
                } else if tag == "filename" {
                    in_filename = true;
                }
            }
            Ok(Event::Text(ref e)) => {
                if in_filename {
                    let raw = e
                        .unescape()
                        .map(|c| c.to_string())
                        .unwrap_or_default();
                    let normalized = normalize_picasa_path(&raw);
                    if !normalized.is_empty() {
                        album.ordered_files.push(normalized);
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_lowercase();
                if tag == "filename" {
                    in_filename = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(AppError::Xml(format!("PAL-Fehler: {err}")));
            }
            _ => {}
        }
        buf.clear();
    }

    Ok(album)
}
