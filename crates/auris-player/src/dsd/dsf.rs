//! DSF (Sony, little-endian) header parser.

use auris_core::{AurisError, Result};

use super::DsdInfo;

fn rd_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn rd_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

/// Parses a DSF chunk per the real format layout (little-endian):
/// 28-byte "DSD " header, then chunks from offset 28.
/// DSF specific: a chunk's size INCLUDES its 12-byte header
/// (id 4 + size u64), so the next chunk is at `pos + size`.
/// "fmt " chunk (52 bytes incl. 12-byte header, 40-byte body): version u32,
/// format id u32, channel type u32, channels u32, rate u32, bits/sample u32,
/// samples/channel u64, block size/channel u32, reserved u32.
pub(super) fn parse_dsf(head: &[u8]) -> Result<DsdInfo> {
    if head.len() < 28 {
        return Err(AurisError::UnsupportedFormat("DSF trop court".into()));
    }
    let mut pos = 28usize;
    let mut fmt: Option<(usize, usize)> = None; // (body offset, body size)
    let mut data: Option<u64> = None; // offset of the data chunk body
    while pos + 12 <= head.len() {
        let id = &head[pos..pos + 4];
        let size = rd_u64(head, pos + 4) as usize; // includes the 12-byte header
        let body = pos + 12;
        if body > head.len() {
            break;
        }
        match id {
            b"fmt " => fmt = Some((body, size.saturating_sub(12))),
            b"data" => {
                data = Some(body as u64);
                break;
            }
            _ => {}
        }
        if size < 12 {
            break;
        }
        pos += size;
    }
    let (foff, fsize) =
        fmt.ok_or_else(|| AurisError::UnsupportedFormat("DSF sans chunk fmt".into()))?;
    if fsize < 36 || foff + 36 > head.len() {
        return Err(AurisError::UnsupportedFormat(
            "chunk fmt DSF tronque".into(),
        ));
    }
    let format_id = rd_u32(head, foff + 4);
    if format_id != 0 {
        return Err(AurisError::UnsupportedFormat(
            "DSF compresse (DST) non supporte".into(),
        ));
    }
    let channels = rd_u32(head, foff + 12);
    let rate = rd_u32(head, foff + 16);
    let samples = rd_u64(head, foff + 24);
    let block_bytes = rd_u32(head, foff + 32) as usize;
    let data_offset =
        data.ok_or_else(|| AurisError::UnsupportedFormat("DSF sans chunk data".into()))?;
    Ok(DsdInfo {
        rate,
        channels: channels as u8,
        samples_per_channel: samples,
        data_offset,
        block_bytes_per_channel: if block_bytes > 0 { block_bytes } else { 4096 },
        interleaved: false,
        lsb_first: true, // DSF: bits LSB-first in each byte (Sony spec)
    })
}
