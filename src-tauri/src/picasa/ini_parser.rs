use crate::picasa::{
    decode_text_lossy, normalize_key, normalize_nfc, parse_album_date, parse_picasa_rotate,
    PicasaAlbumMeta, PicasaFileMeta, PicasaTextOverlay,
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
                        "text" => {
                            let parsed = parse_picasa_text_value(&val);
                            if !parsed.is_empty() {
                                meta.text_overlays = parsed;
                            }
                        }
                        "textactive" => {
                            meta.text_active = Some(val == "1" || val.eq_ignore_ascii_case("true"));
                        }
                        "filters" => {
                            // Some Picasa versions embed `text=1;...` inside `filters=...`
                            if meta.text_overlays.is_empty() {
                                if let Some(idx) = val.find("text=") {
                                    let parsed = parse_picasa_text_value(&val[idx + 5..]);
                                    if !parsed.is_empty() {
                                        meta.text_overlays = parsed;
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Section::None | Section::Other => {}
        }
    }

    // Respect explicit `textactive=0` (hidden Picasa text overlays)
    for meta in result.files.values_mut() {
        if meta.text_active == Some(false) {
            meta.text_overlays.clear();
        }
    }

    result
}

fn unescape_ini(s: &str) -> String {
    s.replace("\\n", "\n").replace("\\r", "")
}

/// Converts a Picasa 32-bit unsigned ARGB integer (e.g. `4294967295` = `0xFFFFFFFF`,
/// `4278190080` = `0xFF000000`) into a CSS `rgba(r, g, b, a)` color string.
fn argb_u32_to_css(argb: u32) -> (String, u8) {
    let a = ((argb >> 24) & 0xff) as u8;
    let r = ((argb >> 16) & 0xff) as u8;
    let g = ((argb >> 8) & 0xff) as u8;
    let b = (argb & 0xff) as u8;
    let alpha = (a as f64) / 255.0;
    (format!("rgba({r}, {g}, {b}, {alpha:.3})"), a)
}

/// Parses Picasa 3 `.picasa.ini` `text=` overlay entries.
///
/// Format:
/// `<count>;<block_len>;<text_len>;<text>;<font>;<x>,<y>,<size>,<angle>;<v1,fill,outline,...>;;...`
///
/// Example:
/// `1;136;11;sample text;Aharoni;0.279301,0.503929,0.033333,0.000000;v1,4294967295,4278190080,128.000000,1.000000,0.364486,0.878906,700,258,49152;;`
pub fn parse_picasa_text_value(raw: &str) -> Vec<PicasaTextOverlay> {
    let mut overlays = Vec::new();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return overlays;
    }

    let Some((count_str, mut rest)) = trimmed.split_once(';') else {
        return overlays;
    };
    let count: usize = match count_str.trim().parse() {
        Ok(c) if c > 0 && c <= 64 => c,
        _ => return overlays,
    };

    for _ in 0..count {
        rest = rest.trim_start_matches(';');
        if rest.is_empty() {
            break;
        }

        // Read `<block_len>;`
        let Some((block_len_str, after_block_len)) = rest.split_once(';') else {
            break;
        };
        let Ok(block_len) = block_len_str.trim().parse::<usize>() else {
            break;
        };

        // Slice block by character count (fallback to full remainder if byte/char lengths diverge)
        let block_end_byte = after_block_len
            .char_indices()
            .nth(block_len)
            .map(|(idx, _)| idx)
            .unwrap_or(after_block_len.len());
        let block = &after_block_len[..block_end_byte];
        rest = &after_block_len[block_end_byte..];

        if let Some(ov) = parse_single_picasa_text_block(block) {
            overlays.push(ov);
        }
    }

    overlays
}

fn parse_single_picasa_text_block(block: &str) -> Option<PicasaTextOverlay> {
    // 1. `<text_len>;<exact text chars>;`
    let (text_len_str, after_len) = block.split_once(';')?;
    let text_len: usize = text_len_str.trim().parse().ok()?;
    let text_end_byte = after_len
        .char_indices()
        .nth(text_len)
        .map(|(idx, _)| idx)
        .unwrap_or(after_len.len());
    let raw_text = &after_len[..text_end_byte];
    let text = unescape_ini(raw_text).trim_end_matches('\0').to_string();
    if text.trim().is_empty() {
        return None;
    }

    let tail = after_len[text_end_byte..].strip_prefix(';')?;
    let mut parts = tail.split(';');
    let font_family = parts
        .next()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Arial")
        .to_string();

    // 2. `<x>,<y>,<size>,<angle>`
    let coords_str = parts.next().unwrap_or("");
    let coords: Vec<f64> = coords_str
        .split(',')
        .filter_map(|p| p.trim().parse::<f64>().ok())
        .collect();
    let x = coords.first().copied().unwrap_or(0.5).clamp(0.0, 1.0);
    let y = coords.get(1).copied().unwrap_or(0.5).clamp(0.0, 1.0);
    let size = coords.get(2).copied().unwrap_or(0.05).clamp(0.01, 0.45);
    let angle_rad = coords.get(3).copied().unwrap_or(0.0);

    // 3. `v1,<fill_argb>,<outline_argb>,<font_pt>,<opacity>,...,<weight>,<flags>,...`
    let style_str = parts.next().unwrap_or("");
    let style_parts: Vec<&str> = style_str.split(',').map(|s| s.trim()).collect();

    let mut fill_color = "rgba(0, 0, 0, 1.000)".to_string();
    let mut outline_color: Option<String> = None;
    let mut bold = false;
    let mut italic = font_family.to_lowercase().contains("italic");

    let offset = if style_parts.first().copied() == Some("v1") {
        1
    } else {
        0
    };

    if let Some(fill_raw) = style_parts.get(offset).and_then(|s| s.parse::<u32>().ok()) {
        let (css, alpha) = argb_u32_to_css(fill_raw);
        if alpha > 0 {
            fill_color = css;
        }
    }
    if let Some(out_raw) = style_parts
        .get(offset + 1)
        .and_then(|s| s.parse::<u32>().ok())
    {
        let (css, alpha) = argb_u32_to_css(out_raw);
        if alpha > 0 && css != fill_color {
            outline_color = Some(css);
        }
    }
    if let Some(weight) = style_parts
        .get(offset + 6)
        .and_then(|s| s.parse::<u32>().ok())
    {
        if weight >= 600 {
            bold = true;
        }
    }
    if let Some(flags) = style_parts
        .get(offset + 7)
        .and_then(|s| s.parse::<u32>().ok())
    {
        // Bit 1 / 0x01 or 0x02 in Picasa's style flags can indicate italic
        if (flags & 0x01) != 0 {
            italic = true;
        }
    }

    Some(PicasaTextOverlay {
        text,
        font_family,
        x,
        y,
        size,
        angle_rad,
        fill_color,
        outline_color,
        bold,
        italic,
    })
}
