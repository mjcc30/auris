//! DSD decoder (uncompressed DSF / DFF) with DoP encoding (DSD over PCM).
//!
//! DoP carries the native DSD stream in 24-bit PCM frames:
//! - 16 DSD bits per frame and per channel (2 low bytes), **the oldest bit
//!   in the high bit (bit 15, slot t0 of the field)**
//! - marker byte 0x05 / 0xFA (alternating each frame) in the high byte
//! - rate = rate_dsd / 16: DSD64 -> 176.4 kHz, DSD128 -> 352.8 kHz, DSD256 -> 705.6 kHz
//!
//! Bit order in files (Sony DSF / Philips DSDIFF spec): DSF
//! stores bits **LSB-first** in each byte, DFF (DSDIFF) **MSB-first**.
//! The 16-bit DoP field receives the oldest bit in its bit 15, hence:
//! DSF -> bit-by-bit reversal of the 16 bits read little-endian (`reverse_bits`),
//! DFF -> simple swap of the two bytes (`swap_bytes`). A wrong order and the
//! DAC locks DoP on the markers but receives a scrambled DSD stream
//! -> residual white noise (observed on iBasso DC03-Pro with the old swap).
//!
//! This is the standard method to deliver native DSD over USB to DoP-
//! compatible DACs, without a specific ASIO driver.

use std::io::{Read, Seek, SeekFrom};

use auris_core::{AurisError, Result};
use auris_sources::SeekRead;

use crate::decoder::{ChunkData, Decoder, OutputSpec, TrackMeta};

/// DoP marker (DoP Open Standard v1.1): 0x05 / 0xFA alternating each
/// frame, identical on all channels of a frame. The DAC requires 32 consecutive
/// marker bytes per channel to lock DoP mode.
fn dop_marker(global_frame: u64) -> i32 {
    if global_frame.is_multiple_of(2) {
        0x05
    } else {
        0xFA
    }
}

#[derive(Debug, Clone)]
pub struct DsdInfo {
    pub rate: u32, // DSD rate in Hz (44100 * 64 * n)
    pub channels: u8,
    pub samples_per_channel: u64,
    pub data_offset: u64,
    pub block_bytes_per_channel: usize,
    /// true for a DSF (bits LSB-first in each byte), false for a DFF
    /// (MSB-first). Used to place the oldest bit in bit 15 (slot
    /// t0) of the 16-bit DoP field.
    pub lsb_first: bool,
}

/// Reorders the 16 DSD bits of a DoP frame: the oldest bit of the stream
/// (slot t0) must land in bit 15 (MSB) of the 16-bit field.
/// `raw` = the 2 DSD bytes read little-endian, `lsb_first` = bit order
/// in the file (true for DSF, false for DFF).
fn dop_bits(raw: u16, lsb_first: bool) -> u16 {
    if lsb_first {
        // DSF (LSB-first): bit 0 of the 1st byte is the oldest -> bit 15
        // of the field, hence the bit-by-bit reversal of the 16 bits.
        raw.reverse_bits()
    } else {
        // DFF (MSB-first): bit 7 of the 1st byte is the oldest -> bit 15
        // of the field after swapping the two bytes.
        raw.swap_bytes()
    }
}

impl DsdInfo {
    /// DoP rate (Hz): DSD64 -> 176400, DSD128 -> 352800, DSD256 -> 705600.
    pub fn dop_rate(&self) -> u32 {
        self.rate / 16
    }
    fn frames_per_block(&self) -> usize {
        self.block_bytes_per_channel * 8 / 16
    }
}

fn rd_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn rd_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}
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

/// Parses the DSF ("DSD ") or DFF ("FRM8"/"DSD ") header.
pub fn parse_header(reader: &mut dyn SeekRead) -> Result<DsdInfo> {
    reader.seek(SeekFrom::Start(0))?;
    let mut head = [0u8; 8192];
    let n = reader.read(&mut head)?;
    let head = &head[..n];
    if head.len() < 12 {
        return Err(AurisError::UnsupportedFormat(
            "fichier DSD trop court".into(),
        ));
    }
    if &head[0..4] == b"DSD " {
        parse_dsf(head)
    } else if &head[0..4] == b"FRM8" {
        parse_dff(reader, head)
    } else {
        Err(AurisError::UnsupportedFormat("ni DSF ni DFF".into()))
    }
}

/// Parses a DSF chunk per the real format layout (little-endian):
/// 28-byte "DSD " header, then chunks from offset 28.
/// DSF specific: a chunk's size INCLUDES its 12-byte header
/// (id 4 + size u64), so the next chunk is at `pos + size`.
/// "fmt " chunk (52 bytes incl. 12-byte header, 40-byte body): version u32,
/// format id u32, channel type u32, channels u32, rate u32, bits/sample u32,
/// samples/channel u64, block size/channel u32, reserved u32.
fn parse_dsf(head: &[u8]) -> Result<DsdInfo> {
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
        lsb_first: true, // DSF: bits LSB-first in each byte (Sony spec)
    })
}

/// Parses a DFF (EA IFF 85, **big-endian**): "FRM8" + form size (u64 BE, 4..12)
/// then form type "DSD " (12..16), then chunks `id(4) + size(u64 BE) + body`
/// from offset 16.
/// "PROP" chunk: "SND " + count (u32 BE) + properties `id(4) + size(u64 BE) + data`
/// (FS = rate u32 BE, CHNL = channels u16 BE, CMPR = compression type 4 bytes).
/// "DSD " chunk: raw DSD data, 4096-byte blocks per channel interleaved.
fn parse_dff(reader: &mut dyn SeekRead, head: &[u8]) -> Result<DsdInfo> {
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
                    let count = rd_u32be(prop, 4);
                    let mut p = 8usize;
                    for _ in 0..count {
                        if p + 12 > prop.len() {
                            break;
                        }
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
                        p = pdata + psize;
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
        pos += 12 + size;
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
        lsb_first: false, // DFF (DSDIFF): bits MSB-first in each byte (Philips convention)
    })
}

/// DSD decoder -> 24-bit DoP frames (i32 of which only the low 24 bits are significant).
pub struct DsdDecoder {
    reader: Box<dyn SeekRead>,
    info: DsdInfo,
    block_buf: Vec<u8>,
    block_valid: usize,
    block_pos: usize,      // DoP frames already consumed in the current block
    block_base_frame: u64, // global index of the 1st frame of the current block
    dop_frames_out: u64,
    meta: TrackMeta,
}

impl DsdDecoder {
    pub fn new(reader: Box<dyn SeekRead>, meta: TrackMeta) -> Result<Self> {
        let mut r = reader;
        let info = parse_header(&mut *r)?;
        if info.channels == 0 || info.rate == 0 {
            return Err(AurisError::UnsupportedFormat("DSD invalide".into()));
        }
        r.seek(SeekFrom::Start(info.data_offset))?;
        Ok(DsdDecoder {
            reader: r,
            info,
            block_buf: Vec::new(),
            block_valid: 0,
            block_pos: 0,
            block_base_frame: 0,
            dop_frames_out: 0,
            meta,
        })
    }

    pub fn info(&self) -> &DsdInfo {
        &self.info
    }

    fn load_next_block(&mut self) -> Result<bool> {
        let bs = self.info.block_bytes_per_channel;
        let ch = self.info.channels as usize;
        let mut buf = vec![0u8; bs * ch];
        let n = self.reader.read(&mut buf)?;
        if n == 0 {
            return Ok(false);
        }
        self.block_base_frame = self.dop_frames_out;
        self.block_buf = buf;
        self.block_valid = n;
        self.block_pos = 0;
        Ok(true)
    }

    fn frames_avail_in_block(&self) -> usize {
        let bs = self.info.block_bytes_per_channel;
        let ch = self.info.channels as usize;
        if self.block_valid >= bs * ch {
            bs / 2
        } else {
            // partial block: only the last plane may be truncated
            self.block_valid.saturating_sub(bs * (ch - 1)).min(bs) / 2
        }
    }
}

impl Decoder for DsdDecoder {
    fn spec(&self) -> OutputSpec {
        OutputSpec {
            rate: self.info.dop_rate(),
            channels: self.info.channels,
            bits: 24,
            is_dsd_dop: true,
        }
    }

    fn duration_secs(&self) -> Option<f64> {
        Some(self.info.samples_per_channel as f64 / self.info.rate as f64)
    }

    fn meta(&self) -> &TrackMeta {
        &self.meta
    }

    fn next_chunk(&mut self, max_frames: usize) -> Result<Option<ChunkData>> {
        let ch = self.info.channels as usize;
        let fpb = self.info.frames_per_block();
        let total_frames = if self.info.samples_per_channel > 0 {
            self.info.samples_per_channel / 16
        } else {
            u64::MAX
        };
        let mut out: Vec<i32> = Vec::with_capacity(max_frames * ch);
        while out.len() / ch < max_frames && self.dop_frames_out < total_frames {
            if self.block_pos >= self.frames_avail_in_block() {
                if !self.load_next_block()? {
                    break;
                }
                if self.frames_avail_in_block() == 0 {
                    break;
                }
            }
            let avail = self.frames_avail_in_block() - self.block_pos;
            let take = avail.min(max_frames - out.len() / ch).min(fpb);
            if take == 0 {
                break;
            }
            let bs = self.info.block_bytes_per_channel;
            for i in 0..take {
                let global_frame = self.block_base_frame + (self.block_pos + i) as u64;
                let marker = dop_marker(global_frame);
                for c in 0..ch {
                    let off = c * bs + (self.block_pos + i) * 2;
                    let raw = u16::from_le_bytes([self.block_buf[off], self.block_buf[off + 1]]);
                    let bits = dop_bits(raw, self.info.lsb_first) as i32;
                    out.push((marker << 16) | bits);
                }
            }
            self.block_pos += take;
            self.dop_frames_out += take as u64;
        }
        if out.is_empty() {
            Ok(None)
        } else {
            Ok(Some(ChunkData::I24Dop(out)))
        }
    }

    fn seek(&mut self, secs: f64) -> Result<()> {
        let samples = (secs.max(0.0) * self.info.rate as f64) as u64;
        let frame = samples / 16;
        let fpb = self.info.frames_per_block() as u64;
        let bs = self.info.block_bytes_per_channel as u64;
        let ch = self.info.channels as u64;
        let block_index = frame / fpb;
        self.reader.seek(SeekFrom::Start(
            self.info.data_offset + block_index * bs * ch,
        ))?;
        self.dop_frames_out = frame;
        self.block_base_frame = block_index * fpb;
        self.block_valid = 0;
        self.block_pos = (frame % fpb) as usize;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{dop_bits, parse_header, DsdDecoder};
    use crate::decoder::{Decoder, TrackMeta};
    use std::io::Cursor;

    /// Builds a minimal in-memory DSF: 2 channels, 8-byte block/channel,
    /// 64 DSD samples/channel (4 DoP frames), data provided.
    fn make_dsf(ch0: &[u8; 8], ch1: &[u8; 8]) -> Cursor<Vec<u8>> {
        let mut b = Vec::new();
        b.extend_from_slice(b"DSD ");
        b.extend_from_slice(&28u64.to_le_bytes()); // chunk header size
        b.extend_from_slice(&0u64.to_le_bytes()); // file size (ignored)
        b.extend_from_slice(&80u64.to_le_bytes()); // data chunk pointer
                                                   // fmt chunk (52 bytes incl. 12-byte header)
        b.extend_from_slice(b"fmt ");
        b.extend_from_slice(&52u64.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes()); // version
        b.extend_from_slice(&0u32.to_le_bytes()); // format id = raw DSD
        b.extend_from_slice(&2u32.to_le_bytes()); // channel type = stereo
        b.extend_from_slice(&2u32.to_le_bytes()); // channels
        b.extend_from_slice(&2_822_400u32.to_le_bytes()); // DSD64
        b.extend_from_slice(&1u32.to_le_bytes()); // bits/sample
        b.extend_from_slice(&64u64.to_le_bytes()); // samples/channel
        b.extend_from_slice(&8u32.to_le_bytes()); // block/channel
        b.extend_from_slice(&0u32.to_le_bytes()); // reserved
        assert_eq!(b.len(), 80);
        // chunk data
        b.extend_from_slice(b"data");
        b.extend_from_slice(&((12 + 16) as u64).to_le_bytes());
        b.extend_from_slice(ch0);
        b.extend_from_slice(ch1);
        Cursor::new(b)
    }

    #[test]
    fn dop_bits_dsf_lsb_first_inverse_les_16_bits() {
        // DSF: bytes LSB-first. The oldest bit (bit 0 of the 1st byte)
        // must land in bit 15 of the DoP field (slot t0 = MSB of the field).
        assert_eq!(dop_bits(0x0281, true), 0x8140);
        // byte0 = 0x01 (only bit0 set) -> it becomes bit 15 of the field.
        assert_eq!(dop_bits(0x0001, true), 0x8000);
        // byte1 = 0x80 (only bit15 set in raw) -> it becomes bit 0 of the field.
        assert_eq!(dop_bits(0x8000, true), 0x0001);
    }

    #[test]
    fn dop_bits_dff_msb_first_echange_les_octets() {
        // DFF: bytes MSB-first -> bit 7 of the 1st byte (oldest) goes
        // into bit 15 of the field by simple byte swap.
        assert_eq!(dop_bits(0x0281, false), 0x8102);
        assert_eq!(dop_bits(0xFFFF, false), 0xFFFF);
    }

    #[test]
    fn dsf_decode_marqueurs_et_ordre_des_bits() {
        let ch0 = [0x81u8, 0x02, 0xFF, 0x00, 0x55, 0xAA, 0x0F, 0xF0];
        let ch1 = [0x01u8, 0x80, 0x00, 0xFF, 0x33, 0xCC, 0xF0, 0x0F];
        let cur = make_dsf(&ch0, &ch1);
        let mut dec = DsdDecoder::new(Box::new(cur), TrackMeta::default()).unwrap();
        assert!(dec.info().lsb_first);
        assert_eq!(dec.spec().rate, 176_400);
        assert_eq!(dec.spec().channels, 2);
        let chunk = dec.next_chunk(16).unwrap().expect("un chunk");
        let crate::decoder::ChunkData::I24Dop(v) = chunk else {
            panic!("attendu I24Dop");
        };
        assert_eq!(v.len(), 4 * 2); // 4 frames x 2 channels
        for f in 0..4usize {
            let marker = if f % 2 == 0 { 0x05 } else { 0xFA };
            for (c, plane) in [(0usize, &ch0), (1usize, &ch1)] {
                let got = v[f * 2 + c];
                let raw = u16::from_le_bytes([plane[f * 2], plane[f * 2 + 1]]);
                let want = (marker << 16) | dop_bits(raw, true) as i32;
                assert_eq!(got, want, "trame {f} canal {c}");
            }
        }
        // frame 0 channel 0, exact value: raw=0x0281 -> field 0x8140 (reverse_bits)
        assert_eq!(v[0], (0x05 << 16) | 0x8140);
        // frame 1 channel 0: raw=0x00FF -> field 0xFF00 (reverse_bits)
        assert_eq!(v[2], (0xFA << 16) | 0xFF00);
    }

    #[test]
    fn parse_header_rejette_format_inconnu() {
        let cur = Cursor::new(vec![0u8; 64]);
        assert!(parse_header(&mut Box::new(cur) as &mut dyn auris_sources::SeekRead).is_err());
    }
}
