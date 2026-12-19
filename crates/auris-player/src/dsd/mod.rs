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
//!
//! Layout: `dsf` and `dff` parse the two containers, `dop` turns the
//! stream into DoP frames; this module holds what they share.

mod dff;
mod dop;
mod dsf;
mod tags;

#[cfg(test)]
pub(crate) mod tests;

use std::io::SeekFrom;

use auris_core::{AurisError, Result};
use auris_sources::SeekRead;

pub use dop::DsdDecoder;
pub(crate) use tags::read_dsd_tags;

/// DoP marker (DoP Open Standard v1.1): 0x05 / 0xFA alternating each
/// frame, identical on all channels of a frame. The DAC requires 32 consecutive
/// marker bytes per channel to lock DoP mode.
pub(crate) fn dop_marker(global_frame: u64) -> i32 {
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
    /// true for a DFF, whose data is interleaved byte by byte (L R L R...);
    /// false for a DSF, whose blocks of `block_bytes_per_channel` are planar.
    pub interleaved: bool,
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
        dsf::parse_dsf(head)
    } else if &head[0..4] == b"FRM8" {
        dff::parse_dff(reader, head)
    } else {
        Err(AurisError::UnsupportedFormat("ni DSF ni DFF".into()))
    }
}
