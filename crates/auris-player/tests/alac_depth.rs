//! ALAC depth (#1089). No container gives it: it is in the configuration of
//! the ALAC decoder, and it also picks the format of the exclusive output.
//!
//! The fixtures are a tenth of a second of a mono 96 kHz sine:
//! `ffmpeg -f lavfi -i sine=frequency=440:sample_rate=96000:duration=0.1 -c:a alac`
//! with `-sample_fmt s16p` (16-bit) or `-sample_fmt s32p` (24-bit).

use std::fs::File;
use std::path::PathBuf;

use auris_core::{AudioFormat, Codec};
use auris_player::wasapi_exclusive::{DeviceFormat, candidates};
use auris_player::{TrackMeta, open_decoder, probe_meta};
use auris_sources::SeekRead;

fn fixture(name: &str) -> Box<dyn SeekRead> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    Box::new(File::open(path).unwrap())
}

/// Depth shown by the library (a scan) and depth asked of the output (playback).
fn depths(name: &str, ext: &str) -> (u8, u8) {
    let (meta, _, _) = probe_meta(fixture(name), ext).unwrap();
    let Some(AudioFormat::Pcm { bits, codec, .. }) = meta.format else {
        panic!("{name}: not PCM: {:?}", meta.format);
    };
    assert_eq!(codec, Some(Codec::Alac), "{name}");
    let played = open_decoder(fixture(name), ext, TrackMeta::default()).unwrap();
    (bits, played.spec().bits)
}

#[test]
fn a_24_bit_alac_file_is_24_bits_1089() {
    assert_eq!(depths("alac24.m4a", "m4a"), (24, 24));
}

#[test]
fn the_exclusive_output_opens_a_24_bit_alac_file_in_24_bits_1089() {
    let played = open_decoder(fixture("alac24.m4a"), "m4a", TrackMeta::default()).unwrap();
    assert_eq!(candidates(&played.spec())[0].0, DeviceFormat::Pcm24Packed);
}

#[test]
fn a_16_bit_alac_file_stays_16_bits_1089() {
    assert_eq!(depths("alac16.m4a", "m4a"), (16, 16));
}

/// CAF gives a depth of 0 for a compressed stream, not no depth at all.
#[test]
fn a_24_bit_alac_file_in_caf_is_24_bits_1089() {
    assert_eq!(depths("alac24.caf", "caf"), (24, 24));
}
