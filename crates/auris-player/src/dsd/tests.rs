use super::{DsdDecoder, dop_bits, parse_header};
use crate::decoder::{Decoder, TrackMeta};
use std::io::Cursor;

/// Builds a minimal in-memory DSF: 2 channels, 8-byte block/channel,
/// 64 DSD samples/channel (4 DoP frames), data provided.
pub(crate) fn make_dsf(ch0: &[u8; 8], ch1: &[u8; 8]) -> Cursor<Vec<u8>> {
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
