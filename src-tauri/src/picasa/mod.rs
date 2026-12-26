pub mod cxf_parser;
pub mod importer;
pub mod ini_parser;
pub mod pal_parser;
pub mod pmp_parser;

use chrono::{Duration, NaiveDate};
use encoding_rs::WINDOWS_1252;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PicasaAlbumMeta {
    pub uid: String,
    pub name: String,
    pub description: String,
    pub album_date: Option<String>,
    pub album_date_display: Option<String>,
    pub ordered_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PicasaTextOverlay {
    pub text: String,
    pub font_family: String,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub angle_rad: f64,
    pub fill_color: String,
    pub outline_color: Option<String>,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PicasaFileMeta {
    pub albums: Vec<String>,
    pub rotation: Option<i32>,
    pub caption: Option<String>,
    pub picasa_uid: Option<String>,
    pub text_overlays: Vec<PicasaTextOverlay>,
    pub text_active: Option<bool>,
}

/// Normalizes text to Unicode NFC (resolves macOS APFS NFD vs Windows NFC mismatches).
pub fn normalize_nfc(input: &str) -> String {
    input.nfc().collect::<String>()
}

/// Normalizes text to NFC and lowercase for cross-platform filename/path matching.
pub fn normalize_key(input: &str) -> String {
    normalize_nfc(input).to_lowercase()
}

/// Decodes raw bytes as UTF-8 (stripping optional BOM), falling back to Windows-1252
/// (common in older German Picasa .picasa.ini files with ä/ö/ü/ß).
pub fn decode_text_lossy(bytes: &[u8]) -> String {
    let stripped = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(stripped) {
        Ok(s) => normalize_nfc(s),
        Err(_) => {
            let (cow, _, _) = WINDOWS_1252.decode(stripped);
            normalize_nfc(&cow)
        }
    }
}

/// Converts a Windows Picasa path like `$My Pictures\iPhoneLibrary\IMG_4324.JPG`
/// or `C:\Users\Oma\Pictures\Urlaub\IMG_1.JPG` into normalized POSIX segments.
pub fn normalize_picasa_path(raw: &str) -> String {
    let nfc = normalize_nfc(raw.trim());
    let mut s = nfc.replace('\\', "/");

    // Strip common Picasa symbolic root tokens
    let prefixes = [
        "$my pictures/",
        "$my documents/my pictures/",
        "$my videos/",
        "[my pictures]/",
    ];
    let lower = s.to_lowercase();
    for p in prefixes {
        if lower.starts_with(p) {
            s = s[p.len()..].to_string();
            break;
        }
    }

    // Strip Windows drive letter e.g. "C:/" or "D:/"
    let bytes = s.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/' {
        s = s[3..].to_string();
    }

    // Trim leading slashes
    s.trim_start_matches('/').to_string()
}

/// Converts Picasa OLE Automation date (days since 1899-12-30) to ISO `YYYY-MM-DD`.
pub fn ole_date_to_iso(days: f64) -> Option<String> {
    if !days.is_finite() || days < 1.0 || days > 100_000.0 {
        return None;
    }
    let epoch = NaiveDate::from_ymd_opt(1899, 12, 30)?;
    let whole_days = days.floor() as i64;
    let date = epoch.checked_add_signed(Duration::days(whole_days))?;
    Some(date.format("%Y-%m-%d").to_string())
}

/// Parses Picasa / German / English album date strings such as:
/// - "September 2020" -> Some("2020-09-01")
/// - "Jänner 2019" / "März 2021" / "Mai 2020" / "Juni 2020" -> Some("2020-06-01")
/// - "2020-09-15" -> Some("2020-09-15")
/// - "44075.0" (OLE float string) -> Some("2020-09-01")
pub fn parse_album_date(raw: &str) -> Option<String> {
    let trimmed = normalize_nfc(raw.trim());
    if trimmed.is_empty() {
        return None;
    }

    // Already ISO YYYY-MM-DD or YYYY-MM
    if trimmed.len() >= 10
        && trimmed.as_bytes()[4] == b'-'
        && trimmed.as_bytes()[7] == b'-'
        && trimmed[0..4].chars().all(|c| c.is_ascii_digit())
    {
        return Some(trimmed[0..10].to_string());
    }
    if trimmed.len() == 7
        && trimmed.as_bytes()[4] == b'-'
        && trimmed[0..4].chars().all(|c| c.is_ascii_digit())
    {
        return Some(format!("{trimmed}-01"));
    }

    // OLE float date string (e.g. "44075.500000" or "44075")
    if let Ok(days) = trimmed.parse::<f64>() {
        if days > 10_000.0 {
            return ole_date_to_iso(days);
        }
        // Plain year e.g. "2020"
        if (1900.0..=2100.0).contains(&days) && trimmed.len() == 4 {
            return Some(format!("{trimmed}-01-01"));
        }
    }

    // German / Austrian / English month + year e.g. "Juni 2020", "Jänner 2019", "15. Mai 2020"
    let lower = trimmed.to_lowercase();
    let months: &[(&[&str], u32)] = &[
        (&["jänner", "jaenner", "januar", "january", "jan"], 1),
        (&["februar", "february", "feb"], 2),
        (&["märz", "maerz", "march", "mar"], 3),
        (&["april", "apr"], 4),
        (&["mai", "may"], 5),
        (&["juni", "june", "jun"], 6),
        (&["juli", "july", "jul"], 7),
        (&["august", "aug"], 8),
        (&["september", "sept", "sep"], 9),
        (&["oktober", "october", "okt", "oct"], 10),
        (&["november", "nov"], 11),
        (&["dezember", "december", "dez", "dec"], 12),
    ];

    let mut found_month: Option<u32> = None;
    let mut found_year: Option<i32> = None;
    let mut found_day: Option<u32> = None;

    for token in lower.split(|c: char| !c.is_alphanumeric()) {
        if token.is_empty() {
            continue;
        }
        if token.len() == 4 && token.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(y) = token.parse::<i32>() {
                if (1900..=2100).contains(&y) {
                    found_year = Some(y);
                    continue;
                }
            }
        }
        if (1..=2).contains(&token.len()) && token.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(d) = token.parse::<u32>() {
                if (1..=31).contains(&d) && found_day.is_none() {
                    found_day = Some(d);
                    continue;
                }
            }
        }
        for (names, m) in months {
            if names.contains(&token) {
                found_month = Some(*m);
                break;
            }
        }
    }

    match (found_year, found_month) {
        (Some(y), Some(m)) => {
            let d = found_day.unwrap_or(1).min(28);
            Some(format!("{y:04}-{m:02}-{d:02}"))
        }
        (Some(y), None) => Some(format!("{y:04}-01-01")),
        _ => None,
    }
}

/// Parses Picasa rotate expression such as `rotate(1)` -> 90, `rotate(2)` -> 180, `rotate(3)` -> 270.
pub fn parse_picasa_rotate(value: &str) -> Option<i32> {
    let trimmed = value.trim().to_lowercase();
    let num_str = if let Some(inner) = trimmed
        .strip_prefix("rotate(")
        .and_then(|s| s.strip_suffix(')'))
    {
        inner.trim()
    } else {
        trimmed.as_str()
    };
    match num_str.parse::<i32>().ok()? {
        0 => Some(0),
        1 => Some(90),
        2 => Some(180),
        3 => Some(270),
        90 | 180 | 270 => Some(num_str.parse::<i32>().ok()?),
        _ => None,
    }
}
