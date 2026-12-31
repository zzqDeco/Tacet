//! Minimal pure-Rust ZIP reader & writer for compressed MusicXML (`.mxl`) archives.

use std::io::{Read, Write};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;

use crate::FormatError;

/// Maximum number of ZIP central-directory entries accepted in an untrusted `.mxl` archive.
const MAX_MXL_ENTRIES: usize = 1_024;
/// Maximum uncompressed byte size accepted for a single `.mxl` ZIP entry (32 MiB ZIP-bomb guard).
const MAX_MXL_ENTRY_BYTES: usize = 32 * 1024 * 1024;

const CONTAINER_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<container>
  <rootfiles>
    <rootfile full-path="score.musicxml" media-type="application/vnd.recordare.musicxml+xml"/>
  </rootfiles>
</container>
"#;

/// Packs a UTF-8 MusicXML document into a standards-compliant compressed `.mxl` ZIP archive.
pub fn write_mxl_archive(musicxml_utf8: &str) -> Result<Vec<u8>, FormatError> {
    write_zip_entries(&[
        ("META-INF/container.xml", CONTAINER_XML.as_bytes()),
        ("score.musicxml", musicxml_utf8.as_bytes()),
    ])
}

/// Packs `(entry_name, raw_bytes)` pairs into a standards-compliant Deflate PKZIP archive.
pub(crate) fn write_zip_entries(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, FormatError> {
    let total_raw: usize = entries.iter().map(|(_, b)| b.len()).sum();
    let mut out = Vec::with_capacity(total_raw / 2 + 512);
    struct CentralRecord<'a> {
        name: &'a str,
        crc: u32,
        comp_size: u32,
        uncomp_size: u32,
        offset: u32,
    }
    let mut central = Vec::with_capacity(entries.len());

    for &(name, raw) in entries {
        let crc = crc32fast::hash(raw);
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(raw)
            .map_err(|e| FormatError::Serialize(format!("zip deflate error: {e}")))?;
        let compressed = enc
            .finish()
            .map_err(|e| FormatError::Serialize(format!("zip finish error: {e}")))?;

        let offset = out.len() as u32;
        let name_bytes = name.as_bytes();
        // Local file header (30 bytes + name)
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&8u16.to_le_bytes()); // method = deflate
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);

        central.push(CentralRecord {
            name,
            crc,
            comp_size: compressed.len() as u32,
            uncomp_size: raw.len() as u32,
            offset,
        });
    }

    let cd_start = out.len() as u32;
    for rec in &central {
        let name_bytes = rec.name.as_bytes();
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version made by
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&8u16.to_le_bytes()); // deflate
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0u16.to_le_bytes()); // date
        out.extend_from_slice(&rec.crc.to_le_bytes());
        out.extend_from_slice(&rec.comp_size.to_le_bytes());
        out.extend_from_slice(&rec.uncomp_size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len
        out.extend_from_slice(&0u16.to_le_bytes()); // disk start
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        out.extend_from_slice(&rec.offset.to_le_bytes());
        out.extend_from_slice(name_bytes);
    }
    let cd_size = (out.len() as u32) - cd_start;

    // End of central directory record (22 bytes)
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk number
    out.extend_from_slice(&0u16.to_le_bytes()); // disk with cd
    out.extend_from_slice(&(central.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len

    Ok(out)
}

#[derive(Debug)]
struct ZipEntry {
    name: String,
    method: u16,
    comp_size: usize,
    local_offset: usize,
}

fn read_u16(bytes: &[u8], off: usize) -> Result<u16, FormatError> {
    let slice = bytes
        .get(off..off + 2)
        .ok_or_else(|| FormatError::Parse("truncated mxl archive".to_owned()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], off: usize) -> Result<u32, FormatError> {
    let slice = bytes
        .get(off..off + 4)
        .ok_or_else(|| FormatError::Parse("truncated mxl archive".to_owned()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn inflate_entry(bytes: &[u8], entry: &ZipEntry) -> Result<Vec<u8>, FormatError> {
    let sig = read_u32(bytes, entry.local_offset)?;
    if sig != 0x0403_4b50 {
        return Err(FormatError::Parse("invalid ZIP local header".to_owned()));
    }
    let name_len = read_u16(bytes, entry.local_offset + 26)? as usize;
    let extra_len = read_u16(bytes, entry.local_offset + 28)? as usize;
    let data_start = entry.local_offset + 30 + name_len + extra_len;
    let data_end = data_start
        .checked_add(entry.comp_size)
        .ok_or_else(|| FormatError::Parse("mxl entry overflow".to_owned()))?;
    let payload = bytes
        .get(data_start..data_end)
        .ok_or_else(|| FormatError::Parse("truncated mxl entry data".to_owned()))?;

    match entry.method {
        0 => {
            if payload.len() > MAX_MXL_ENTRY_BYTES {
                return Err(FormatError::Parse(
                    "mxl entry exceeds maximum uncompressed size (32 MiB)".to_owned(),
                ));
            }
            Ok(payload.to_vec())
        }
        8 => {
            let dec = DeflateDecoder::new(payload);
            let mut limited = dec.take((MAX_MXL_ENTRY_BYTES as u64) + 1);
            let mut buf = Vec::new();
            limited
                .read_to_end(&mut buf)
                .map_err(|e| FormatError::Parse(format!("mxl inflate failed: {e}")))?;
            if buf.len() > MAX_MXL_ENTRY_BYTES {
                return Err(FormatError::Parse(
                    "mxl entry exceeds maximum uncompressed size (32 MiB)".to_owned(),
                ));
            }
            Ok(buf)
        }
        other => Err(FormatError::Parse(format!(
            "unsupported ZIP compression method {other}"
        ))),
    }
}

fn parse_zip_entries(bytes: &[u8]) -> Result<Vec<ZipEntry>, FormatError> {
    if bytes.len() < 22 {
        return Err(FormatError::Parse("zip archive too short".to_owned()));
    }
    let search_start = bytes.len().saturating_sub(65_557);
    let mut eocd_pos = None;
    for i in (search_start..=bytes.len() - 22).rev() {
        if bytes[i..i + 4] == 0x0605_4b50u32.to_le_bytes() {
            eocd_pos = Some(i);
            break;
        }
    }
    let eocd = eocd_pos.ok_or_else(|| FormatError::Parse("missing ZIP EOCD record".to_owned()))?;
    let count = read_u16(bytes, eocd + 10)? as usize;
    if count > MAX_MXL_ENTRIES {
        return Err(FormatError::Parse(format!(
            "zip archive entry count ({count}) exceeds maximum limit ({MAX_MXL_ENTRIES})"
        )));
    }
    let cd_offset = read_u32(bytes, eocd + 16)? as usize;

    let mut pos = cd_offset;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let sig = read_u32(bytes, pos)?;
        if sig != 0x0201_4b50 {
            return Err(FormatError::Parse(
                "invalid ZIP central directory header".to_owned(),
            ));
        }
        let method = read_u16(bytes, pos + 10)?;
        let comp_size = read_u32(bytes, pos + 20)? as usize;
        let name_len = read_u16(bytes, pos + 28)? as usize;
        let extra_len = read_u16(bytes, pos + 30)? as usize;
        let comment_len = read_u16(bytes, pos + 32)? as usize;
        let local_offset = read_u32(bytes, pos + 42)? as usize;
        let name_bytes = bytes
            .get(pos + 46..pos + 46 + name_len)
            .ok_or_else(|| FormatError::Parse("truncated ZIP filename".to_owned()))?;
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        entries.push(ZipEntry {
            name,
            method,
            comp_size,
            local_offset,
        });
        pos += 46 + name_len + extra_len + comment_len;
    }
    Ok(entries)
}

/// Extracts the first matching candidate entry (case-insensitive) from a PKZIP archive,
/// enforcing the 32 MiB ZIP-bomb ceiling.
pub(crate) fn extract_zip_entry_bytes(
    bytes: &[u8],
    candidates: &[&str],
) -> Result<Vec<u8>, FormatError> {
    let entries = parse_zip_entries(bytes)?;
    for &cand in candidates {
        if let Some(entry) = entries.iter().find(|e| e.name.eq_ignore_ascii_case(cand)) {
            return inflate_entry(bytes, entry);
        }
    }
    // Fallback: match by suffix (e.g. `.gpif`).
    for &cand in candidates {
        if let Some(suffix) = cand.strip_prefix('*') {
            if let Some(entry) = entries
                .iter()
                .find(|e| e.name.to_ascii_lowercase().ends_with(suffix))
            {
                return inflate_entry(bytes, entry);
            }
        }
    }
    Err(FormatError::Parse(format!(
        "no matching entry ({}) found in ZIP archive",
        candidates.join(", ")
    )))
}

/// Extracts the primary MusicXML UTF-8 document from a compressed `.mxl` ZIP buffer.
pub fn extract_mxl_musicxml(bytes: &[u8]) -> Result<String, FormatError> {
    let entries = parse_zip_entries(bytes)?;

    // Prefer META-INF/container.xml rootfile declaration if present.
    let mut preferred_path: Option<String> = None;
    if let Some(container_entry) = entries
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case("META-INF/container.xml"))
    {
        if let Ok(raw_container) = inflate_entry(bytes, container_entry) {
            if let Ok(text) = decode_xml_bytes(&raw_container) {
                if let Ok(xml) = roxmltree::Document::parse_with_options(
                    &text,
                    roxmltree::ParsingOptions {
                        allow_dtd: true,
                        ..Default::default()
                    },
                ) {
                    preferred_path = xml
                        .descendants()
                        .find(|n| n.has_tag_name("rootfile"))
                        .and_then(|n| n.attribute("full-path"))
                        .map(str::to_owned);
                }
            }
        }
    }

    let target = preferred_path
        .as_deref()
        .and_then(|p| entries.iter().find(|e| e.name == p))
        .or_else(|| {
            entries.iter().find(|e| {
                !e.name.starts_with("META-INF/")
                    && (e.name.ends_with(".musicxml") || e.name.ends_with(".xml"))
            })
        })
        .ok_or_else(|| FormatError::Parse("no MusicXML score entry inside .mxl".to_owned()))?;

    let raw_xml = inflate_entry(bytes, target)?;
    decode_xml_bytes(&raw_xml)
}

/// Decodes UTF-8 (with optional BOM), UTF-16 LE (`FF FE`), or UTF-16 BE (`FE FF`) XML bytes.
pub(crate) fn decode_xml_bytes(raw: &[u8]) -> Result<String, FormatError> {
    if raw.len() >= 2 && raw[0] == 0xFF && raw[1] == 0xFE {
        let units: Vec<u16> = raw[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        return String::from_utf16(&units)
            .map_err(|e| FormatError::Parse(format!("invalid XML UTF-16LE: {e}")));
    }
    if raw.len() >= 2 && raw[0] == 0xFE && raw[1] == 0xFF {
        let units: Vec<u16> = raw[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_be_bytes(*b))
            .collect();
        return String::from_utf16(&units)
            .map_err(|e| FormatError::Parse(format!("invalid XML UTF-16BE: {e}")));
    }
    let slice = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
    String::from_utf8(slice.to_vec())
        .map_err(|e| FormatError::Parse(format!("invalid XML UTF-8: {e}")))
}
