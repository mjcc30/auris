//! Tests of the DSD -> DoP decoder (auris-player): DSF header, DoP rate,
//! 0x05/0xFA markers and 24-bit packing.

use std::io::Cursor;

use auris_player::decoder::{ChunkData, Decoder, TrackMeta};
use auris_player::dsd::{DsdDecoder, parse_header};

/// Builds a DSF file conforming to the real format (little-endian).
/// DSF specific: a chunk's size includes its 12-byte header.
/// 28-byte "DSD " header, "fmt " chunk of 52 bytes (body 40) at 28,
/// "data" chunk at 80, data at 92.
fn make_dsf(rate: u32, channels: u32, block_bytes: u32, samples: u64, data: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"DSD "); // 0..4
    v.extend_from_slice(&28u64.to_le_bytes()); // 4..12 DSD chunk size (header included)
    v.extend_from_slice(&0u64.to_le_bytes()); // 12..20 total file size
    v.extend_from_slice(&0u64.to_le_bytes()); // 20..28 metadata pointer
    v.extend_from_slice(b"fmt "); // 28..32
    v.extend_from_slice(&52u64.to_le_bytes()); // 32..40 fmt chunk size = 52 (header included)
    v.extend_from_slice(&1u32.to_le_bytes()); // 40..44 format version
    v.extend_from_slice(&0u32.to_le_bytes()); // 44..48 format id = 0 (raw DSD)
    v.extend_from_slice(&1u32.to_le_bytes()); // 48..52 channel type (1 = stereo)
    v.extend_from_slice(&channels.to_le_bytes()); // 52..56
    v.extend_from_slice(&rate.to_le_bytes()); // 56..60 DSD rate
    v.extend_from_slice(&1u32.to_le_bytes()); // 60..64 bits per sample = 1
    v.extend_from_slice(&samples.to_le_bytes()); // 64..72 samples per channel
    v.extend_from_slice(&block_bytes.to_le_bytes()); // 72..76 block size per channel
    v.extend_from_slice(&0u32.to_le_bytes()); // 76..80 reserved (fmt body = 40 bytes)
    v.extend_from_slice(b"data"); // 80..84
    v.extend_from_slice(&((data.len() + 12) as u64).to_le_bytes()); // 84..92 data chunk size (header included)
    v.extend_from_slice(data); // data_offset = 92
    v
}

/// Builds a minimal DFF conforming to the DSDIFF spec (big-endian): FRM8 +
/// "DSD " form, PROP chunk holding "SND " followed DIRECTLY by the FS, CHNL
/// and CMPR sub-chunks (no count field), then the "DSD " data chunk.
fn make_dff(rate: u32, channels: u16, data: &[u8]) -> Vec<u8> {
    let be32 = |v: u32| v.to_be_bytes();
    let be64 = |v: u64| v.to_be_bytes();
    let mut prop = Vec::new();
    prop.extend_from_slice(b"SND ");
    prop.extend_from_slice(b"FS  ");
    prop.extend_from_slice(&be64(4));
    prop.extend_from_slice(&be32(rate));
    prop.extend_from_slice(b"CHNL");
    prop.extend_from_slice(&be64(2 + 4 * channels as u64));
    prop.extend_from_slice(&channels.to_be_bytes());
    for c in 0..channels {
        prop.extend_from_slice(if c == 0 { b"SLFT" } else { b"SRGT" });
    }
    prop.extend_from_slice(b"CMPR");
    prop.extend_from_slice(&be64(4 + 1 + 14 + 1)); // id + count byte + "not compressed" + pad
    prop.extend_from_slice(b"DSD ");
    prop.push(14);
    prop.extend_from_slice(b"not compressed");
    prop.push(0); // pad: the pstring (1 + 14 bytes) is odd, sub-chunk sizes stay even
    let mut v = Vec::new();
    v.extend_from_slice(b"FRM8");
    v.extend_from_slice(&be64(0)); // form size (irrelevant for parsing)
    v.extend_from_slice(b"DSD ");
    v.extend_from_slice(b"FVER");
    v.extend_from_slice(&be64(4));
    v.extend_from_slice(&be32(0x0105_0000));
    v.extend_from_slice(b"PROP");
    v.extend_from_slice(&be64(prop.len() as u64));
    v.extend_from_slice(&prop);
    v.extend_from_slice(b"DSD ");
    v.extend_from_slice(&be64(data.len() as u64));
    v.extend_from_slice(data);
    v
}

#[test]
fn parse_dsf_header() {
    let data = vec![0u8; 8192];
    let dsf = make_dsf(2_822_400, 2, 4096, 16 * 64, &data); // DSD64, 64 DoP frames
    let mut cur = Cursor::new(dsf);
    let info = parse_header(&mut cur).unwrap();
    assert_eq!(info.rate, 2_822_400);
    assert_eq!(info.channels, 2);
    assert_eq!(info.block_bytes_per_channel, 4096);
    assert_eq!(info.samples_per_channel, 16 * 64);
    assert_eq!(info.data_offset, 92);
    assert_eq!(info.dop_rate(), 176_400); // DSD64 -> 176.4 kHz
}

#[test]
fn parse_dff_header_big_endian() {
    let data = vec![0u8; 8192];
    let dff = make_dff(2_822_400, 2, &data);
    let mut cur = Cursor::new(dff);
    let info = parse_header(&mut cur).unwrap();
    assert_eq!(info.rate, 2_822_400);
    assert_eq!(info.channels, 2);
    assert_eq!(info.block_bytes_per_channel, 4096);
    assert_eq!(info.samples_per_channel, 8192 * 8 / 2);
    assert_eq!(info.dop_rate(), 176_400);
}

/// First 104 bytes of a REAL DSF file (DSD64 stereo, decaud.io):
/// 28-byte "DSD " header, "fmt " at 28 (size 52 including header),
/// "data" at 80, data at 92. Guard against a parse aligned on a fake
/// test layout (DSF chunk sizes = including the 12-byte header).
const REAL_DSF_HEADER: [u8; 104] = [
    0x44, 0x53, 0x44, 0x20, 0x1c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x5f, 0xad, 0xf8, 0x03,
    0x00, 0x00, 0x00, 0x00, 0x5c, 0x40, 0xf6, 0x03, 0x00, 0x00, 0x00, 0x00, 0x66, 0x6d, 0x74, 0x20,
    0x34, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x11, 0x2b, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x00, 0xdb, 0xd8, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x64, 0x61, 0x74, 0x61, 0x0c, 0x40, 0xf6, 0x03, 0x00, 0x00, 0x00, 0x00, 0x96, 0x69, 0x9a, 0x59,
    0x9a, 0x9a, 0x69, 0xa6, 0x6a, 0xa6, 0xa5, 0xa9,
];

#[test]
fn parse_dsf_header_fichier_reel() {
    // real DSF header + 4096 bytes of fake "data"
    let mut file = REAL_DSF_HEADER.to_vec();
    file.extend_from_slice(&vec![0u8; 4096 * 2]);
    let mut cur = Cursor::new(file);
    let info = parse_header(&mut cur).unwrap();
    assert_eq!(info.rate, 2_822_400); // DSD64
    assert_eq!(info.channels, 2);
    assert_eq!(info.block_bytes_per_channel, 4096);
    assert_eq!(info.samples_per_channel, 0x0FD8DB00);
    assert_eq!(info.data_offset, 92);
    assert_eq!(info.dop_rate(), 176_400);
}

#[test]
fn dop_rate_par_niveau() {
    for (rate, dop) in [
        (44100 * 64, 176_400u32),
        (44100 * 128, 352_800),
        (44100 * 256, 705_600), // DSD256 -> 705.6 kHz
    ] {
        let dsf = make_dsf(rate, 2, 4096, 16, &vec![0u8; 8192]);
        let mut cur = Cursor::new(dsf);
        assert_eq!(parse_header(&mut cur).unwrap().dop_rate(), dop);
    }
}

#[test]
fn parse_header_erreurs() {
    let mut court = Cursor::new(vec![0u8; 4]);
    assert!(parse_header(&mut court).is_err());
    let mut magic = Cursor::new(b"RIFF....WAVE".to_vec());
    assert!(parse_header(&mut magic).is_err());
    // compressed DSF (DST, format id != 0, at offset 44 in the real layout) rejected
    let mut dsf = make_dsf(2_822_400, 2, 4096, 16, &vec![0u8; 8192]);
    dsf[44..48].copy_from_slice(&1u32.to_le_bytes());
    let mut cur = Cursor::new(dsf);
    assert!(parse_header(&mut cur).is_err());
}

#[test]
fn dop_packing_marqueurs() {
    // 64 DoP frames, 2 channels. DSF = bytes LSB-first (Sony spec): the bit the
    // oldest (bit 0 of the 1st byte) must land in bit 15 of the DoP field
    // (slot t0 = MSB of the field) -> reverse_bits(0x8080) = 0x0101.
    let frames = 64u64;
    let data = vec![0x80u8; 4096 * 2];
    let dsf = make_dsf(2_822_400, 2, 4096, 16 * frames, &data);
    let mut dec = DsdDecoder::new(Box::new(Cursor::new(dsf)), TrackMeta::default()).unwrap();

    let spec = dec.spec();
    assert_eq!(spec.rate, 176_400);
    assert_eq!(spec.channels, 2);
    assert!(spec.is_dsd_dop);
    assert!((dec.duration_secs().unwrap() - frames as f64 * 16.0 / 2_822_400.0).abs() < 1e-9);

    let chunk = dec.next_chunk(frames as usize).unwrap().unwrap();
    let ChunkData::I24Dop(v) = chunk else {
        panic!("attendu I24Dop")
    };
    assert_eq!(v.len(), frames as usize * 2);
    for f in 0..frames as usize {
        for c in 0..2 {
            let s = v[f * 2 + c];
            let low = (s & 0xFFFF) as u16;
            let marker = s >> 16;
            assert_eq!(
                low, 0x0101,
                "reverse_bits des 16 bits DSD dans les bits bas (trame {f})"
            );
            let attendu = if f % 2 == 0 { 0x05 } else { 0xFA };
            assert_eq!(marker, attendu, "marqueur DoP trame {f}");
        }
    }
    // DAC lock condition: 32 consecutive frames, each with
    // a valid 0x05/0xFA marker on each channel (never 0x00)
    for f in 0..32usize {
        for c in 0..2 {
            let m = v[f * 2 + c] >> 16;
            assert!(
                m == 0x05 || m == 0xFA,
                "marqueur absent trame {f} canal {c}"
            );
        }
    }
    // end of track afterwards
    assert!(dec.next_chunk(64).unwrap().is_none());
}

/// DFF "DSD " data is interleaved byte by byte (L R L R...), MSB-first: the
/// oldest bit is bit 7 of the 1st byte, so each channel's 2 bytes are swapped.
/// Two blocks of 4096 bytes/channel plus a partial one, to cross the block
/// boundaries of the decoder.
#[test]
fn dop_packing_dff_entrelace_octet_par_octet() {
    let n = 4096 * 2 + 100; // bytes per channel
    let ch0: Vec<u8> = (0..n).map(|i| (i * 7) as u8).collect();
    let ch1: Vec<u8> = (0..n).map(|i| (i * 13 + 5) as u8).collect();
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        data.push(ch0[i]);
        data.push(ch1[i]);
    }
    let dff = make_dff(2_822_400, 2, &data);
    let mut dec = DsdDecoder::new(Box::new(Cursor::new(dff)), TrackMeta::default()).unwrap();
    assert!(!dec.info().lsb_first);
    let frames = n / 2;
    let mut all = Vec::new();
    while let Some(ChunkData::I24Dop(v)) = dec.next_chunk(1000).unwrap() {
        all.extend(v);
    }
    assert_eq!(all.len(), frames * 2);
    for f in 0..frames {
        for (c, plane) in [(0usize, &ch0), (1usize, &ch1)] {
            let want = ((plane[f * 2] as i32) << 8) | plane[f * 2 + 1] as i32;
            let got = all[f * 2 + c];
            assert_eq!(got & 0xFFFF, want, "trame {f} canal {c}");
            assert_eq!(got >> 16, if f % 2 == 0 { 0x05 } else { 0xFA });
        }
    }
}

#[test]
fn dop_seek_dff_reste_aligne_sur_les_canaux() {
    let n = 4096 * 2;
    let mut data = Vec::new();
    for i in 0..n {
        data.push(0x10u8); // left
        data.push((i / 2) as u8 ^ 0x55); // right
    }
    let dff = make_dff(2_822_400, 2, &data);
    let mut dec = DsdDecoder::new(Box::new(Cursor::new(dff)), TrackMeta::default()).unwrap();
    let frame = 2500usize; // inside the 2nd block
    dec.seek(frame as f64 * 16.0 / 2_822_400.0).unwrap();
    let ChunkData::I24Dop(v) = dec.next_chunk(1).unwrap().unwrap() else {
        panic!("attendu I24Dop")
    };
    assert_eq!(v[0] & 0xFFFF, 0x1010);
    // right bytes 2f and 2f+1 both hold (f ^ 0x55) since the value is i / 2
    let b0 = frame as u8 ^ 0x55;
    let b1 = b0;
    assert_eq!(v[1] & 0xFFFF, ((b0 as i32) << 8) | b1 as i32);
}

#[test]
fn dop_seek_reprend_marqueur() {
    let frames = 64u64;
    let data = vec![0xCDu8; 4096 * 2];
    let dsf = make_dsf(2_822_400, 2, 4096, 16 * frames, &data);
    let mut dec = DsdDecoder::new(Box::new(Cursor::new(dsf)), TrackMeta::default()).unwrap();
    // seek to frame 32: samples = 32*16, even frame -> marker 0x05
    dec.seek(32.0 * 16.0 / 2_822_400.0).unwrap();
    let chunk = dec.next_chunk(1).unwrap().unwrap();
    let ChunkData::I24Dop(v) = chunk else {
        panic!("attendu I24Dop")
    };
    assert_eq!(v[0] >> 16, 0x05);
    // DSF (LSB-first) 0xCDCD -> reverse_bits: 0xCDCD -> 0xB3B3
    assert_eq!((v[0] & 0xFFFF) as u16, 0xB3B3);
}
