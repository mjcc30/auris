//! ID3v2 tag reading for DSD containers (DSF / DFF) — #795.
//!
//! DSF/DFF files carry their metadata in an ID3v2 tag located AFTER the DSD
//! data: the decoder (dsd/dop.rs) never reads it, and the probe
//! (decoder.rs probe_meta_with_path) used to pass a default TrackMeta, which
//! produced "Album inconnu" / "Artiste inconnu" in the Info panel for every
//! DSF/DFF, whatever the transport (the dsf/dff branch ignores local_path).
//!
//! DSF (little-endian): the 28-byte "DSD " header carries at offset 20..28 a
//! pointer (u64 LE) to the metadata chunk, typically an "ID3 " chunk
//! (4-byte id + u64 LE size INCLUDING the 12-byte header) whose body is an
//! ID3v2 tag. DFF (big-endian): chunks are walked from offset 16
//! (4-byte id + u64 BE body size + pad byte when odd) and the tag lives in
//! an "ID3 " chunk.
//!
//! The ID3v2 parser is deliberately minimal (v2.3 / v2.4, text frames): it
//! feeds apply_raw_tag, which already knows the useful frames. Any read
//! error yields a default TrackMeta (best-effort): a corrupt ID3 must never
//! break the probe or playback.

use std::io::SeekFrom;

use auris_core::Result;
use auris_sources::SeekRead;

use crate::decoder::{TrackMeta, apply_raw_tag};

/// Max tag size read (guard against corrupt files).
const MAX_TAG_BYTES: u64 = 8 * 1024 * 1024;
/// Max chunks walked in DFF (guard against loops).
const MAX_CHUNKS: usize = 64;

/// Reads the ID3v2 tags of a DSD container. `ext` is "dsf" or "dff".
/// Best-effort: the caller turns any error into a default TrackMeta; errors
/// are propagated here so tests stay explicit.
pub(crate) fn read_dsd_tags(reader: &mut dyn SeekRead, ext: &str) -> Result<TrackMeta> {
    match ext {
        "dsf" => read_dsf_tags(reader),
        "dff" => read_dff_tags(reader),
        _ => Ok(TrackMeta::default()),
    }
}

fn read_exact_at(reader: &mut dyn SeekRead, offset: u64, buf: &mut [u8]) -> Result<usize> {
    reader.seek(SeekFrom::Start(offset))?;
    let mut total = 0usize;
    while total < buf.len() {
        let n = reader.read(&mut buf[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(total)
}

fn rd_u64_le(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

fn rd_u64_be(b: &[u8], off: usize) -> u64 {
    u64::from_be_bytes(b[off..off + 8].try_into().unwrap())
}

/// DSF: follows the header metadata pointer (offset 20..28).
fn read_dsf_tags(reader: &mut dyn SeekRead) -> Result<TrackMeta> {
    let mut head = [0u8; 28];
    if read_exact_at(reader, 0, &mut head)? < 28 || &head[0..4] != b"DSD " {
        return Ok(TrackMeta::default());
    }
    let ptr = rd_u64_le(&head, 20);
    if ptr == 0 {
        return Ok(TrackMeta::default());
    }
    let mut chunk_head = [0u8; 12];
    if read_exact_at(reader, ptr, &mut chunk_head)? < 12 {
        return Ok(TrackMeta::default());
    }
    if &chunk_head[0..4] == b"ID3 " {
        // "ID3 " chunk: the size includes the 12-byte header.
        let size = rd_u64_le(&chunk_head, 4).saturating_sub(12);
        let body = read_capped(reader, ptr + 12, size)?;
        return Ok(parse_id3v2(&body));
    }
    if &chunk_head[0..3] == b"ID3" {
        // Raw ID3v2 tag (no chunk wrapper): the 10-byte header carries the
        // synchsafe size.
        let mut id3_head = [0u8; 10];
        if read_exact_at(reader, ptr, &mut id3_head)? < 10 {
            return Ok(TrackMeta::default());
        }
        let size = synchsafe(&id3_head[6..10]) as u64;
        let body = read_capped(reader, ptr + 10, size)?;
        let mut full = id3_head.to_vec();
        full.extend_from_slice(&body);
        return Ok(parse_id3v2(&full));
    }
    // The pointer targets something else (data chunk, etc.): no tags.
    Ok(TrackMeta::default())
}

/// DFF: walks chunks from offset 16 until the "ID3 " chunk.
fn read_dff_tags(reader: &mut dyn SeekRead) -> Result<TrackMeta> {
    let mut pos = 16u64;
    for _ in 0..MAX_CHUNKS {
        let mut hdr = [0u8; 12];
        if read_exact_at(reader, pos, &mut hdr)? < 12 {
            break;
        }
        let id = &hdr[0..4];
        let size = rd_u64_be(&hdr, 4);
        if id == b"ID3 " {
            let body = read_capped(reader, pos + 12, size)?;
            return Ok(parse_id3v2(&body));
        }
        if size == 0 {
            break;
        }
        pos += 12 + size + (size & 1); // pad byte when the body size is odd
    }
    Ok(TrackMeta::default())
}

fn read_capped(reader: &mut dyn SeekRead, offset: u64, size: u64) -> Result<Vec<u8>> {
    let n = size.min(MAX_TAG_BYTES) as usize;
    let mut buf = vec![0u8; n];
    let got = read_exact_at(reader, offset, &mut buf)?;
    buf.truncate(got);
    Ok(buf)
}

/// ID3 "synchsafe" size (7 useful bits per byte).
fn synchsafe(b: &[u8]) -> u32 {
    ((b[0] as u32 & 0x7F) << 21)
        | ((b[1] as u32 & 0x7F) << 14)
        | ((b[2] as u32 & 0x7F) << 7)
        | (b[3] as u32 & 0x7F)
}

/// Parses an ID3v2 tag (v2.3 / v2.4) and applies known text frames via
/// apply_raw_tag. Unknown frames (TXXX, APIC…) are ignored.
fn parse_id3v2(bytes: &[u8]) -> TrackMeta {
    let mut meta = TrackMeta::default();
    if bytes.len() < 10 || &bytes[0..3] != b"ID3" {
        return meta;
    }
    let major = bytes[3];
    if major != 3 && major != 4 {
        return meta; // v2.2 (3-character ids) unsupported
    }
    let flags = bytes[5];
    let tag_size = synchsafe(&bytes[6..10]) as usize;
    let end = (10 + tag_size).min(bytes.len());
    let mut body = &bytes[10..end];

    // Unsynchronisation (v2.3: whole tag; v2.4: per frame, not handled here).
    let mut unsync_buf: Vec<u8> = Vec::new();
    if major == 3 && flags & 0x80 != 0 {
        let mut i = 0usize;
        while i < body.len() {
            unsync_buf.push(body[i]);
            if body[i] == 0xFF && i + 1 < body.len() && body[i + 1] == 0x00 {
                i += 1; // skip the inserted 0x00
            }
            i += 1;
        }
        body = &unsync_buf;
    }
    // Extended header.
    if flags & 0x40 != 0 && body.len() >= 4 {
        let skip = if major == 3 {
            4 + u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize
        } else {
            synchsafe(&body[0..4]) as usize
        };
        body = &body[skip.min(body.len())..];
    }

    let mut pos = 0usize;
    while pos + 10 <= body.len() {
        let id = &body[pos..pos + 4];
        if id[0] == 0 {
            break; // padding
        }
        let frame_size = if major == 4 {
            synchsafe(&body[pos + 4..pos + 8]) as usize
        } else {
            u32::from_be_bytes([body[pos + 4], body[pos + 5], body[pos + 6], body[pos + 7]])
                as usize
        };
        let fbody_start = pos + 10;
        let fbody_end = (fbody_start + frame_size).min(body.len());
        if fbody_start > fbody_end {
            break;
        }
        let fbody = &body[fbody_start..fbody_end];
        // Text frames only (T…), excluding TXXX (description + value).
        if id[0] == b'T'
            && id != b"TXXX"
            && !fbody.is_empty()
            && let Some(text) = decode_text_frame(fbody)
            && let Ok(id_str) = std::str::from_utf8(id)
        {
            apply_raw_tag(&mut meta, id_str, &text);
        }
        pos = fbody_end;
        if frame_size == 0 {
            break;
        }
    }
    meta
}

/// Decodes the body of an ID3 text frame (encoding byte + text).
fn decode_text_frame(fbody: &[u8]) -> Option<String> {
    let (enc, raw) = fbody.split_first()?;
    let text = match enc {
        0x00 => raw.iter().map(|&b| b as char).collect::<String>(), // latin-1
        0x03 => String::from_utf8_lossy(raw).into_owned(),          // UTF-8
        0x01 => decode_utf16(raw, true),                            // UTF-16 + BOM
        0x02 => decode_utf16(raw, false),                           // UTF-16BE
        _ => return None,
    };
    let trimmed = text.trim_end_matches('\0').to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn decode_utf16(raw: &[u8], default_little: bool) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(raw.len() / 2);
    let mut little = default_little;
    let mut i = 0usize;
    // A BOM always wins over the encoding's default endianness.
    if raw.len() >= 2 {
        if raw[0] == 0xFF && raw[1] == 0xFE {
            little = true;
            i = 2;
        } else if raw[0] == 0xFE && raw[1] == 0xFF {
            little = false;
            i = 2;
        }
    }
    while i + 1 < raw.len() {
        let u = if little {
            u16::from_le_bytes([raw[i], raw[i + 1]])
        } else {
            u16::from_be_bytes([raw[i], raw[i + 1]])
        };
        if u == 0 {
            break; // NUL terminator
        }
        units.push(u);
        i += 2;
    }
    char::decode_utf16(units)
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}
