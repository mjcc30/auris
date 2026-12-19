//! DFF / DSDIFF (Philips, big-endian) header parser.

use std::io::SeekFrom;

use auris_core::{AurisError, Result};
use auris_sources::SeekRead;

use super::DsdInfo;

// DFF is big-endian (unlike DSF).
fn rd_u16be(b: &[u8], off: usize) -> u16 {
    u16::from_be_bytes([b[off], b[off + 1]])
}
fn rd_u32be(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn rd_u64be(b: &[u8], off: usize) -> u64 {
    u64::from_be_bytes(b[off..off + 8].try_into().unwrap())
}

/// Parses a DFF (EA IFF 85, **big-endian**): "FRM8" + form size (u64 BE, 4..12)
/// then form type "DSD " (12..16), then chunks `id(4) + size(u64 BE) + body`
/// from offset 16.
/// "PROP" chunk: "SND " followed directly by the sub-chunks
/// `id(4) + size(u64 BE) + data` up to the end of the chunk, no count field
/// (FS = rate u32 BE, CHNL = channels u16 BE + ids, CMPR = compression type 4
/// bytes + name). Odd-sized chunks are followed by a pad byte (EA IFF 85).
/// "DSD " chunk: raw DSD data, interleaved byte by byte (L R L R...).
pub(super) fn parse_dff(reader: &mut dyn SeekRead, head: &[u8]) -> Result<DsdInfo> {
    if head.len() < 16 || &head[12..16] != b"DSD " {
        return Err(AurisError::UnsupportedFormat("DFF sans form DSD".into()));
    }
    let mut rate = 0u32;
    let mut channels = 0u16;
    let mut compressed = false;
    let mut pos = 16u64;
    let mut data_offset = None;
    let mut data_size = 0u64;
    loop {
        reader.seek(SeekFrom::Start(pos))?;
        let mut hdr = [0u8; 12];
        if reader.read(&mut hdr)? < 12 {
            break;
        }
        let id = &hdr[0..4];
        let size = rd_u64be(&hdr, 4);
        match id {
            b"PROP" => {
                let mut prop = vec![0u8; (size.min(65536)) as usize];
                let pn = reader.read(&mut prop)?;
                let prop = &prop[..pn];
                if prop.len() >= 8 && &prop[0..4] == b"SND " {
                    let mut p = 4usize;
                    while p + 12 <= prop.len() {
                        let pid = &prop[p..p + 4];
                        let psize = rd_u64be(prop, p + 4) as usize;
                        let pdata = p + 12;
                        match pid {
                            b"FS  " if pdata + 4 <= prop.len() => rate = rd_u32be(prop, pdata),
                            b"CHNL" if pdata + 2 <= prop.len() => channels = rd_u16be(prop, pdata),
                            b"CMPR"
                                if pdata + 4 <= prop.len()
                                    && &prop[pdata..pdata + 4] != b"DSD " =>
                            {
                                compressed = true;
                            }
                            _ => {}
                        }
                        p = pdata.saturating_add(psize + (psize & 1));
                    }
                }
            }
            b"DSD " => {
                data_offset = Some(pos + 12);
                data_size = size;
                break;
            }
            _ => {}
        }
        pos += 12 + size + (size & 1);
        if size == 0 {
            break;
        }
    }
    if compressed {
        return Err(AurisError::UnsupportedFormat(
            "DFF compresse (DST) non supporte".into(),
        ));
    }
    if rate == 0 || channels == 0 {
        return Err(AurisError::UnsupportedFormat("DFF sans FS/CHNL".into()));
    }
    let data_offset =
        data_offset.ok_or_else(|| AurisError::UnsupportedFormat("DFF sans chunk DSD".into()))?;
    let samples = if data_size > 0 {
        data_size * 8 / channels as u64
    } else {
        let total = reader.seek(SeekFrom::End(0))?;
        total.saturating_sub(data_offset) * 8 / channels as u64
    };
    Ok(DsdInfo {
        rate,
        channels: channels as u8,
        samples_per_channel: samples,
        data_offset,
        block_bytes_per_channel: 4096,
        interleaved: true,
        lsb_first: false, // DFF (DSDIFF): bits MSB-first in each byte (Philips convention)
    })
}
