use crate::error::{AppError, AppResult};
use crate::picasa::{decode_text_lossy, normalize_nfc, normalize_picasa_path, parse_album_date};
use quick_xml::events::Event;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedCxf {
    pub album_uid: Option<String>,
    pub album_title: Option<String>,
    pub album_date_display: Option<String>,
    pub album_date_iso: Option<String>,
    pub source_files: Vec<String>,
    pub source_uids: Vec<String>,
}

pub fn parse_cxf_file(path: &Path) -> AppResult<ParsedCxf> {
    let bytes = std::fs::read(path)?;
    let content = decode_text_lossy(&bytes);
    parse_cxf_str(&content)
}

pub fn parse_cxf_str(content: &str) -> AppResult<ParsedCxf> {
    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(true);

    let mut out = ParsedCxf {
        album_uid: None,
        album_title: None,
        album_date_display: None,
        album_date_iso: None,
        source_files: Vec::new(),
        source_uids: Vec::new(),
    };

    let mut current_tag: Option<String> = None;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_lowercase();
                if tag == "collage" {
                    for attr in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(attr.key.as_ref()).to_lowercase();
                        if k == "albumuid" {
                            if let Ok(val) = attr.unescape_value() {
                                let v = val.trim().to_lowercase();
                                if !v.is_empty() {
                                    out.album_uid = Some(v);
                                }
                            }
                        }
                    }
                }
                current_tag = Some(tag);
            }
            Ok(Event::Text(ref e)) => {
                if let Some(tag) = &current_tag {
                    let text = e
                        .unescape()
                        .map(|c| normalize_nfc(c.trim()))
                        .unwrap_or_default();
                    if text.is_empty() {
                        continue;
                    }
                    match tag.as_str() {
                        "albumtitle" => out.album_title = Some(text),
                        "albumdate" => {
                            out.album_date_iso = parse_album_date(&text);
                            out.album_date_display = Some(text);
                        }
                        "src" => out.source_files.push(normalize_picasa_path(&text)),
                        "uid" => out.source_uids.push(text.to_lowercase()),
                        _ => {}
                    }
                }
            }
            Ok(Event::End(_)) => {
                current_tag = None;
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(AppError::Xml(format!("CXF-Fehler: {err}")));
            }
            _ => {}
        }
        buf.clear();
    }

    Ok(out)
}
