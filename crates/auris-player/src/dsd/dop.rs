//! DSD decoder producing 24-bit DoP frames from a parsed DSF / DFF file.

use std::io::{Seek, SeekFrom};

use auris_core::{AurisError, Result};
use auris_sources::SeekRead;

use super::{DsdInfo, dop_bits, dop_marker, parse_header};
use crate::decoder::{ChunkData, Decoder, OutputSpec, TrackMeta};

/// DSD decoder -> 24-bit DoP frames (i32 of which only the low 24 bits are significant).
pub struct DsdDecoder {
    reader: Box<dyn SeekRead>,
    info: DsdInfo,
    block_buf: Vec<u8>,
    block_valid: usize,
    block_pos: usize,      // DoP frames already consumed in the current block
    pending_skip: usize,   // frames to skip in the next loaded block (after a seek)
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
            pending_skip: 0,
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
        let n = if self.info.interleaved {
            // Split L R L R... into one plane per channel; a truncated
            // tail keeps the "only the last plane is short" shape.
            let mut planar = vec![0u8; bs * ch];
            for (i, byte) in buf[..n].iter().enumerate() {
                planar[(i % ch) * bs + i / ch] = *byte;
            }
            buf = planar;
            bs * (ch - 1) + n / ch
        } else {
            n
        };
        let skip = std::mem::take(&mut self.pending_skip);
        self.block_base_frame = self.dop_frames_out - skip as u64;
        self.block_buf = buf;
        self.block_valid = n;
        self.block_pos = skip;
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
        self.block_pos = 0;
        self.pending_skip = (frame % fpb) as usize;
        Ok(())
    }
}
