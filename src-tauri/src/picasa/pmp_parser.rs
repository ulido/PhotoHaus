use crate::picasa::{decode_text_lossy, ole_date_to_iso, PicasaAlbumMeta};
use std::collections::HashMap;
use std::path::Path;

const PMP_MAGIC: u32 = 0x3fcccccd;

#[derive(Debug, Default)]
pub struct ParsedDb3 {
    pub albums: HashMap<String, PicasaAlbumMeta>,
    /// Keyed by lowercase NFC filename -> caption
    pub captions_by_filename: HashMap<String, String>,
    pub warnings: Vec<String>,
}

#[derive(Debug)]
#[allow(dead_code)]
enum PmpColumn {
    Strings(Vec<String>),
    U32s(Vec<u32>),
    F64s(Vec<f64>),
    U8s(Vec<u8>),
    U64s(Vec<u64>),
    U16s(Vec<u16>),
}

/// Parses a single Picasa 3 `.pmp` columnar binary file.
/// Header layout (20 bytes):
///   [0..4]   magic = 0x3fcccccd (little-endian)
///   [4..6]   field_type (u16): 0=str, 1=u32, 2=f64, 3=u8, 4=u64, 5=u16, 6=str, 7=u32
///   [6..8]   unknown (u16)
///   [8..12]  const (0x1332)
///   [12..16] unknown (u32)
///   [16..20] record_count (u32)
fn parse_pmp_file(path: &Path) -> Result<PmpColumn, String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if data.len() < 20 {
        return Err(format!("{}: Datei zu kurz", path.display()));
    }
    let magic = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    if magic != PMP_MAGIC {
        return Err(format!(
            "{}: Ungültige PMP-Signatur 0x{magic:08x}",
            path.display()
        ));
    }
    let field_type = u16::from_le_bytes([data[4], data[5]]);
    let count = u32::from_le_bytes([data[16], data[17], data[18], data[19]]) as usize;
    let payload = &data[20..];

    match field_type {
        0 | 6 => {
            let mut out = Vec::with_capacity(count.min(100_000));
            let mut pos = 0usize;
            for _ in 0..count {
                if pos >= payload.len() {
                    break;
                }
                let end = payload[pos..]
                    .iter()
                    .position(|&b| b == 0)
                    .map(|rel| pos + rel)
                    .unwrap_or(payload.len());
                out.push(decode_text_lossy(&payload[pos..end]));
                pos = (end + 1).min(payload.len());
            }
            Ok(PmpColumn::Strings(out))
        }
        1 | 7 => {
            let mut out = Vec::with_capacity(count.min(100_000));
            for i in 0..count {
                let off = i * 4;
                if off + 4 > payload.len() {
                    break;
                }
                out.push(u32::from_le_bytes([
                    payload[off],
                    payload[off + 1],
                    payload[off + 2],
                    payload[off + 3],
                ]));
            }
            Ok(PmpColumn::U32s(out))
        }
        2 => {
            let mut out = Vec::with_capacity(count.min(100_000));
            for i in 0..count {
                let off = i * 8;
                if off + 8 > payload.len() {
                    break;
                }
                out.push(f64::from_le_bytes([
                    payload[off],
                    payload[off + 1],
                    payload[off + 2],
                    payload[off + 3],
                    payload[off + 4],
                    payload[off + 5],
                    payload[off + 6],
                    payload[off + 7],
                ]));
            }
            Ok(PmpColumn::F64s(out))
        }
        3 => {
            let end = count.min(payload.len());
            Ok(PmpColumn::U8s(payload[..end].to_vec()))
        }
        4 => {
            let mut out = Vec::with_capacity(count.min(100_000));
            for i in 0..count {
                let off = i * 8;
                if off + 8 > payload.len() {
                    break;
                }
                out.push(u64::from_le_bytes([
                    payload[off],
                    payload[off + 1],
                    payload[off + 2],
                    payload[off + 3],
                    payload[off + 4],
                    payload[off + 5],
                    payload[off + 6],
                    payload[off + 7],
                ]));
            }
            Ok(PmpColumn::U64s(out))
        }
        5 => {
            let mut out = Vec::with_capacity(count.min(100_000));
            for i in 0..count {
                let off = i * 2;
                if off + 2 > payload.len() {
                    break;
                }
                out.push(u16::from_le_bytes([payload[off], payload[off + 1]]));
            }
            Ok(PmpColumn::U16s(out))
        }
        other => Err(format!(
            "{}: Unbekannter PMP-Feldtyp {other}",
            path.display()
        )),
    }
}

fn read_string_col(db3_dir: &Path, filename: &str, warnings: &mut Vec<String>) -> Vec<String> {
    let path = db3_dir.join(filename);
    if !path.exists() {
        return vec![];
    }
    match parse_pmp_file(&path) {
        Ok(PmpColumn::Strings(v)) => v,
        Ok(_) => {
            warnings.push(format!("{filename}: Unerwarteter Spaltentyp"));
            vec![]
        }
        Err(e) => {
            warnings.push(e);
            vec![]
        }
    }
}

fn read_f64_col(db3_dir: &Path, filename: &str, warnings: &mut Vec<String>) -> Vec<f64> {
    let path = db3_dir.join(filename);
    if !path.exists() {
        return vec![];
    }
    match parse_pmp_file(&path) {
        Ok(PmpColumn::F64s(v)) => v,
        Ok(_) => {
            warnings.push(format!("{filename}: Unerwarteter Datums-Spaltentyp"));
            vec![]
        }
        Err(e) => {
            warnings.push(e);
            vec![]
        }
    }
}

/// Reads enrichment metadata (albums, descriptions, dates, image captions) from a Picasa `db3` directory.
/// Fails soft per table so missing or unknown Picasa versions never abort an import.
pub fn parse_db3_dir(db3_dir: &Path) -> ParsedDb3 {
    let mut parsed = ParsedDb3::default();
    if !db3_dir.exists() || !db3_dir.is_dir() {
        return parsed;
    }

    // 1. Albums table: albumdata_uid.pmp, albumdata_name.pmp, albumdata_description.pmp, albumdata_date.pmp, albumdata_token.pmp
    let uids = read_string_col(db3_dir, "albumdata_uid.pmp", &mut parsed.warnings);
    let names = read_string_col(db3_dir, "albumdata_name.pmp", &mut parsed.warnings);
    let descs = read_string_col(db3_dir, "albumdata_description.pmp", &mut parsed.warnings);
    let dates = read_f64_col(db3_dir, "albumdata_date.pmp", &mut parsed.warnings);
    let tokens = read_string_col(db3_dir, "albumdata_token.pmp", &mut parsed.warnings);

    for i in 0..uids.len() {
        let uid = uids[i].trim().to_lowercase();
        if uid.is_empty() {
            continue;
        }
        // Only treat real Picasa albums (token starts with "]album:" or non-empty uid without path separator)
        let is_album = tokens
            .get(i)
            .map(|t| t.starts_with("]album:") || t.is_empty())
            .unwrap_or(true);
        if !is_album {
            continue;
        }
        let name = names.get(i).cloned().unwrap_or_default().trim().to_string();
        if name.is_empty() {
            continue;
        }
        let description = descs.get(i).cloned().unwrap_or_default().trim().to_string();
        let album_date = dates.get(i).copied().and_then(ole_date_to_iso);

        parsed.albums.insert(
            uid.clone(),
            PicasaAlbumMeta {
                uid,
                name,
                description,
                album_date_display: album_date.clone(),
                album_date,
                ordered_files: vec![],
            },
        );
    }

    // 2. Image captions: imagedata_filename.pmp + imagedata_caption.pmp
    let filenames = read_string_col(db3_dir, "imagedata_filename.pmp", &mut parsed.warnings);
    let captions = read_string_col(db3_dir, "imagedata_caption.pmp", &mut parsed.warnings);
    for i in 0..filenames.len().min(captions.len()) {
        let cap = captions[i].trim();
        let fname = filenames[i].trim();
        if !cap.is_empty() && !fname.is_empty() {
            parsed
                .captions_by_filename
                .entry(fname.to_lowercase())
                .or_insert_with(|| cap.to_string());
        }
    }

    parsed
}
