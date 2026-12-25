use crate::picasa::{
    decode_text_lossy, normalize_key, normalize_nfc, parse_album_date, parse_picasa_rotate,
    PicasaAlbumMeta, PicasaFileMeta,
};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Default)]
pub struct ParsedIniFolder {
    pub albums: HashMap<String, PicasaAlbumMeta>,
    /// Keyed by normalized lowercase NFC filename (e.g. "img_4324.jpg")
    pub files: HashMap<String, PicasaFileMeta>,
}

pub fn parse_picasa_ini_file(path: &Path) -> std::io::Result<ParsedIniFolder> {
    let bytes = std::fs::read(path)?;
    let content = decode_text_lossy(&bytes);
    Ok(parse_picasa_ini_str(&content))
}

pub fn parse_picasa_ini_str(content: &str) -> ParsedIniFolder {
    let mut result = ParsedIniFolder::default();

    enum Section {
        None,
        Album(String),
        File(String),
        Other,
    }

    let mut current = Section::None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }

        if line.starts_with('[') && line.ends_with(']') {
            let header = &line[1..line.len() - 1];
            let header_lower = header.to_lowercase();
            if let Some(uid) = header_lower.strip_prefix(".album:") {
                let uid_clean = uid.trim().to_string();
                result
                    .albums
                    .entry(uid_clean.clone())
                    .or_insert_with(|| PicasaAlbumMeta {
                        uid: uid_clean.clone(),
                        ..Default::default()
                    });
                current = Section::Album(uid_clean);
            } else if header_lower == "picasa"
                || header_lower == "contacts"
                || header_lower == "contacts2"
                || header_lower.starts_with('.')
            {
                current = Section::Other;
            } else {
                let key = normalize_key(header);
                result.files.entry(key.clone()).or_default();
                current = Section::File(key);
            }
            continue;
        }

        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_lowercase();
        let val = normalize_nfc(v.trim());

        match &current {
            Section::Album(uid) => {
                if let Some(alb) = result.albums.get_mut(uid) {
                    match key.as_str() {
                        "name" => alb.name = val,
                        "description" => alb.description = unescape_ini(&val),
                        "date" => {
                            alb.album_date = parse_album_date(&val);
                            if alb.album_date_display.is_none() {
                                alb.album_date_display = alb.album_date.clone();
                            }
                        }
                        _ => {}
                    }
                }
            }
            Section::File(file_key) => {
                if let Some(meta) = result.files.get_mut(file_key) {
                    match key.as_str() {
                        "albums" => {
                            for raw_uid in val.split(',') {
                                let uid = raw_uid.trim().to_lowercase();
                                if !uid.is_empty() && !meta.albums.contains(&uid) {
                                    meta.albums.push(uid);
                                }
                            }
                        }
                        "rotate" => {
                            if let Some(deg) = parse_picasa_rotate(&val) {
                                meta.rotation = Some(deg);
                            }
                        }
                        "caption" => {
                            let c = unescape_ini(&val);
                            if !c.is_empty() {
                                meta.caption = Some(c);
                            }
                        }
                        "uid" => {
                            if !val.is_empty() {
                                meta.picasa_uid = Some(val.to_lowercase());
                            }
                        }
                        _ => {}
                    }
                }
            }
            Section::None | Section::Other => {}
        }
    }

    result
}

fn unescape_ini(s: &str) -> String {
    s.replace("\\n", "\n").replace("\\r", "")
}
