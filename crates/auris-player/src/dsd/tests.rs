use super::{DsdDecoder, dop_bits, parse_header, read_dsd_tags};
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

// --- #795: ID3 tags of DSD containers (DSF/DFF) ---

/// Builds an ID3v2.3 text frame (encoding 0x03 = UTF-8).
fn id3v23_frame(id: &[u8; 4], text: &str) -> Vec<u8> {
    let mut body = vec![0x03u8];
    body.extend_from_slice(text.as_bytes());
    let mut f = Vec::new();
    f.extend_from_slice(id);
    f.extend_from_slice(&(body.len() as u32).to_be_bytes()); // v2.3: u32 BE
    f.extend_from_slice(&[0u8, 0u8]); // flags
    f.extend_from_slice(&body);
    f
}

/// Builds an ID3v2.3 tag from frames (synchsafe size, no flags).
fn id3v23_tag(frames: &[Vec<u8>]) -> Vec<u8> {
    let mut body = Vec::new();
    for f in frames {
        body.extend_from_slice(f);
    }
    let n = body.len();
    let mut t = Vec::new();
    t.extend_from_slice(b"ID3");
    t.push(3u8); // major version 2.3
    t.push(0u8); // revision
    t.push(0u8); // flags
    t.push(((n >> 21) & 0x7F) as u8); // synchsafe size
    t.push(((n >> 14) & 0x7F) as u8);
    t.push(((n >> 7) & 0x7F) as u8);
    t.push((n & 0x7F) as u8);
    t.extend_from_slice(&body);
    t
}

fn test_tag() -> Vec<u8> {
    id3v23_tag(&[
        id3v23_frame(b"TIT2", "Blue"),
        id3v23_frame(b"TPE1", "Joni Mitchell"),
        id3v23_frame(b"TALB", "Blue"),
        id3v23_frame(b"TPE2", "Joni Mitchell"),
        id3v23_frame(b"TRCK", "5"),
        id3v23_frame(b"TYER", "1971"),
    ])
}

fn assert_tags_795(meta: &TrackMeta) {
    assert_eq!(meta.title.as_deref(), Some("Blue"));
    assert_eq!(meta.artist.as_deref(), Some("Joni Mitchell"));
    assert_eq!(meta.album.as_deref(), Some("Blue"));
    assert_eq!(meta.album_artist.as_deref(), Some("Joni Mitchell"));
    assert_eq!(meta.track_number, Some(5));
    assert_eq!(meta.year, Some(1971));
}

/// Builds a DSF whose header metadata pointer (offset 20..28) targets an
/// "ID3 " chunk appended after the data chunk (#795).
fn make_dsf_with_id3(tag: &[u8]) -> Cursor<Vec<u8>> {
    let ch0 = [0x81u8, 0x02, 0xFF, 0x00, 0x55, 0xAA, 0x0F, 0xF0];
    let ch1 = [0x01u8, 0x80, 0x00, 0xFF, 0x33, 0xCC, 0xF0, 0x0F];
    let mut b = Vec::new();
    b.extend_from_slice(b"DSD ");
    b.extend_from_slice(&28u64.to_le_bytes());
    b.extend_from_slice(&0u64.to_le_bytes()); // file size (ignored)
    let ptr_pos = b.len();
    b.extend_from_slice(&0u64.to_le_bytes()); // metadata pointer, patched below
    b.extend_from_slice(b"fmt ");
    b.extend_from_slice(&52u64.to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&2u32.to_le_bytes());
    b.extend_from_slice(&2u32.to_le_bytes());
    b.extend_from_slice(&2_822_400u32.to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&64u64.to_le_bytes());
    b.extend_from_slice(&8u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(b.len(), 80);
    b.extend_from_slice(b"data");
    b.extend_from_slice(&((12 + 16) as u64).to_le_bytes());
    b.extend_from_slice(&ch0);
    b.extend_from_slice(&ch1);
    let id3_offset = b.len() as u64;
    b[ptr_pos..ptr_pos + 8].copy_from_slice(&id3_offset.to_le_bytes());
    b.extend_from_slice(b"ID3 ");
    b.extend_from_slice(&((12 + tag.len()) as u64).to_le_bytes());
    b.extend_from_slice(tag);
    Cursor::new(b)
}

/// Builds a DFF (big-endian) with an "ID3 " chunk after the DSD data (#795).
fn make_dff_with_id3(tag: &[u8]) -> Cursor<Vec<u8>> {
    let mut b = Vec::new();
    b.extend_from_slice(b"FRM8");
    b.extend_from_slice(&0u64.to_be_bytes()); // form size (ignored)
    b.extend_from_slice(b"DSD ");
    // PROP chunk: "SND " + FS + CHNL (2 channels)
    let mut prop = Vec::new();
    prop.extend_from_slice(b"SND ");
    prop.extend_from_slice(b"FS  ");
    prop.extend_from_slice(&4u64.to_be_bytes());
    prop.extend_from_slice(&2_822_400u32.to_be_bytes());
    prop.extend_from_slice(b"CHNL");
    prop.extend_from_slice(&4u64.to_be_bytes());
    prop.extend_from_slice(&2u16.to_be_bytes()); // channels
    prop.extend_from_slice(&[1u8, 2u8]); // channel ids
    b.extend_from_slice(b"PROP");
    b.extend_from_slice(&(prop.len() as u64).to_be_bytes());
    b.extend_from_slice(&prop);
    // DSD data chunk (16 bytes interleaved)
    b.extend_from_slice(b"DSD ");
    b.extend_from_slice(&16u64.to_be_bytes());
    b.extend_from_slice(&[0x81u8; 16]);
    // ID3 chunk
    b.extend_from_slice(b"ID3 ");
    b.extend_from_slice(&(tag.len() as u64).to_be_bytes());
    b.extend_from_slice(tag);
    Cursor::new(b)
}

#[test]
fn dsf_probe_lit_les_tags_id3_795() {
    let cur = make_dsf_with_id3(&test_tag());
    let (meta, spec, dur) = crate::decoder::probe_meta(Box::new(cur), "dsf").unwrap();
    assert_tags_795(&meta);
    // the DSD probe itself is unchanged
    assert_eq!(spec.rate, 176_400);
    assert!(dur.unwrap() > 0.0);
}

#[test]
fn dff_probe_lit_les_tags_id3_795() {
    let cur = make_dff_with_id3(&test_tag());
    let (meta, spec, _dur) = crate::decoder::probe_meta(Box::new(cur), "dff").unwrap();
    assert_tags_795(&meta);
    assert_eq!(spec.rate, 176_400);
}

#[test]
fn dsf_sans_chunk_id3_reste_sans_tags_795() {
    // make_dsf: the field at offset 20..28 is 80 (points at the data chunk,
    // not at an ID3) → no tags, no panic, probe still OK.
    let cur = make_dsf(&[0u8; 8], &[0u8; 8]);
    let (meta, spec, _dur) = crate::decoder::probe_meta(Box::new(cur), "dsf").unwrap();
    assert_eq!(meta.title, None);
    assert_eq!(meta.album, None);
    assert_eq!(spec.rate, 176_400);
}

// --- #795 edge battery: kill the boundary mutants of dsd/tags.rs ---

fn read_tags(cur: Cursor<Vec<u8>>, ext: &str) -> TrackMeta {
    let mut r: Box<dyn auris_sources::SeekRead> = Box::new(cur);
    read_dsd_tags(&mut *r, ext).unwrap()
}

/// 28-byte "DSD " header with the given metadata pointer.
fn dsf_head(ptr: u64) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"DSD ");
    b.extend_from_slice(&28u64.to_le_bytes());
    b.extend_from_slice(&0u64.to_le_bytes());
    b.extend_from_slice(&ptr.to_le_bytes());
    b
}

/// DSF with fmt+data chunks; `tail` is appended right after data (offset 108)
/// and `ptr` must point at it (0 = no tail).
fn dsf_with_tail(ptr: u64, tail: &[u8]) -> Cursor<Vec<u8>> {
    let mut b = dsf_head(ptr);
    b.extend_from_slice(b"fmt ");
    b.extend_from_slice(&52u64.to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&2u32.to_le_bytes());
    b.extend_from_slice(&2u32.to_le_bytes());
    b.extend_from_slice(&2_822_400u32.to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&64u64.to_le_bytes());
    b.extend_from_slice(&8u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&28u64.to_le_bytes());
    b.extend_from_slice(&[0x81u8; 16]);
    assert_eq!(b.len(), 108);
    if ptr != 0 {
        assert_eq!(ptr as usize, b.len());
        b.extend_from_slice(tail);
    }
    Cursor::new(b)
}

/// Wraps a raw ID3 tag in a DSF "ID3 " chunk.
fn id3_chunk(tag: &[u8]) -> Vec<u8> {
    let mut c = Vec::new();
    c.extend_from_slice(b"ID3 ");
    c.extend_from_slice(&((12 + tag.len()) as u64).to_le_bytes());
    c.extend_from_slice(tag);
    c
}

/// ID3 frame with an explicit encoding byte and raw payload.
fn id3_frame_raw(id: &[u8; 4], enc: u8, payload: &[u8]) -> Vec<u8> {
    let mut body = vec![enc];
    body.extend_from_slice(payload);
    let mut f = Vec::new();
    f.extend_from_slice(id);
    f.extend_from_slice(&(body.len() as u32).to_be_bytes());
    f.extend_from_slice(&[0u8, 0u8]);
    f.extend_from_slice(&body);
    f
}

/// ID3 tag with explicit major version and flags (synchsafe tag size).
fn id3_tag(major: u8, flags: u8, frames: &[Vec<u8>]) -> Vec<u8> {
    let mut body = Vec::new();
    for f in frames {
        body.extend_from_slice(f);
    }
    let n = body.len();
    let mut t = vec![b'I', b'D', b'3', major, 0u8, flags];
    t.push(((n >> 21) & 0x7F) as u8);
    t.push(((n >> 14) & 0x7F) as u8);
    t.push(((n >> 7) & 0x7F) as u8);
    t.push((n & 0x7F) as u8);
    t.extend_from_slice(&body);
    t
}

/// v2.4 frame: synchsafe frame size.
fn id3v24_frame(id: &[u8; 4], text: &str) -> Vec<u8> {
    let mut body = vec![0x03u8];
    body.extend_from_slice(text.as_bytes());
    let n = body.len();
    let mut f = Vec::new();
    f.extend_from_slice(id);
    f.push(((n >> 21) & 0x7F) as u8);
    f.push(((n >> 14) & 0x7F) as u8);
    f.push(((n >> 7) & 0x7F) as u8);
    f.push((n & 0x7F) as u8);
    f.extend_from_slice(&[0u8, 0u8]);
    f.extend_from_slice(&body);
    f
}

fn utf16le_bom(s: &str) -> Vec<u8> {
    let mut v = vec![0xFFu8, 0xFE];
    for u in s.encode_utf16() {
        v.extend_from_slice(&u.to_le_bytes());
    }
    v.extend_from_slice(&[0u8, 0]);
    v
}

fn utf16be(s: &str) -> Vec<u8> {
    let mut v = Vec::new();
    for u in s.encode_utf16() {
        v.extend_from_slice(&u.to_be_bytes());
    }
    v.extend_from_slice(&[0u8, 0]);
    v
}

#[test]
fn dsf_tags_pointeur_zero_795() {
    let meta = read_tags(dsf_with_tail(0, &[]), "dsf");
    assert_eq!(meta.title, None);
    assert_eq!(meta.album, None);
}

#[test]
fn dsf_tags_en_tete_tronquee_795() {
    // fewer than 28 bytes: default, no panic
    let meta = read_tags(Cursor::new(b"DSD ".to_vec()), "dsf");
    assert_eq!(meta.title, None);
    // 27 bytes exactly (boundary of the < 28 check)
    let mut b = dsf_head(0);
    b.truncate(27);
    let meta = read_tags(Cursor::new(b), "dsf");
    assert_eq!(meta.title, None);
}

#[test]
fn dsf_tags_mauvais_magique_meme_avec_id3_795() {
    // bad magic BUT a valid ID3 chunk at the pointer: the magic check must win
    // (kills the || -> && mutant that would read the tags anyway).
    let tag = id3v23_tag(&[id3v23_frame(b"TIT2", "Blue")]);
    let mut bytes = dsf_with_tail(108, &id3_chunk(&tag)).into_inner();
    bytes[0..4].copy_from_slice(b"FRM8");
    let meta = read_tags(Cursor::new(bytes), "dsf");
    assert_eq!(meta.title, None);
}

#[test]
fn dsf_tags_chunk_tronque_795() {
    // pointer near EOF with fewer than 12 bytes left: default, no panic
    let mut b = dsf_with_tail(108, b"ID3 ").into_inner();
    b.truncate(112); // only 4 bytes of the chunk header remain
    let meta = read_tags(Cursor::new(b), "dsf");
    assert_eq!(meta.title, None);
}

#[test]
fn dsf_tags_tag_brut_sans_chunk_795() {
    // pointer straight at a raw ID3v2 header (no "ID3 " chunk wrapper)
    let tag = id3v23_tag(&[
        id3v23_frame(b"TIT2", "Blue"),
        id3v23_frame(b"TPE1", "Joni Mitchell"),
    ]);
    let meta = read_tags(dsf_with_tail(108, &tag), "dsf");
    assert_eq!(meta.title.as_deref(), Some("Blue"));
    assert_eq!(meta.artist.as_deref(), Some("Joni Mitchell"));
}

#[test]
fn dsf_tags_chunk_inconnu_795() {
    let mut junk = Vec::new();
    junk.extend_from_slice(b"JUNK");
    junk.extend_from_slice(&20u64.to_le_bytes());
    junk.extend_from_slice(&[0u8; 8]);
    let meta = read_tags(dsf_with_tail(108, &junk), "dsf");
    assert_eq!(meta.title, None);
}

#[test]
fn dsf_tags_encodage_latin1_795() {
    // encoding 0x00: byte 0xE9 must decode as U+00E9
    let tag = id3v23_tag(&[id3_frame_raw(
        b"TIT2",
        0x00,
        &[b'B', b'l', b'u', b'e', 0xE9],
    )]);
    let meta = read_tags(dsf_with_tail(108, &id3_chunk(&tag)), "dsf");
    assert_eq!(meta.title.as_deref(), Some("Blueé"));
}

#[test]
fn dsf_tags_encodage_utf16_795() {
    let tag = id3v23_tag(&[
        id3_frame_raw(b"TIT2", 0x01, &utf16le_bom("Blue")),
        id3_frame_raw(b"TPE1", 0x02, &utf16be("Joni Mitchell")),
    ]);
    let meta = read_tags(dsf_with_tail(108, &id3_chunk(&tag)), "dsf");
    assert_eq!(meta.title.as_deref(), Some("Blue"));
    assert_eq!(meta.artist.as_deref(), Some("Joni Mitchell"));
}

#[test]
fn dsf_tags_unsynchronisation_795() {
    // v2.3 unsync flag: 0xFF 0x00 in the body must collapse to 0xFF,
    // decoded as latin-1 (encoding 0x00) -> U+00FF
    let payload = [b'A', 0xFF, 0x00, b'B']; // 0x00 inserted by unsynchronisation
    let tag = id3_tag(3, 0x80, &[id3_frame_raw(b"TIT2", 0x00, &payload)]);
    let meta = read_tags(dsf_with_tail(108, &id3_chunk(&tag)), "dsf");
    assert_eq!(meta.title.as_deref(), Some("A\u{FF}B"));
}

#[test]
fn dsf_tags_en_tete_etendue_v23_795() {
    // extended header (v2.3): 4-byte size + size bytes, then frames
    let frames = id3v23_frame(b"TIT2", "Blue");
    let mut body = Vec::new();
    body.extend_from_slice(&6u32.to_be_bytes()); // ext header size = 6
    body.extend_from_slice(&[0u8; 6]); // ext header data
    body.extend_from_slice(&frames);
    let n = body.len();
    let mut tag = vec![b'I', b'D', b'3', 3u8, 0u8, 0x40u8];
    tag.push(((n >> 21) & 0x7F) as u8);
    tag.push(((n >> 14) & 0x7F) as u8);
    tag.push(((n >> 7) & 0x7F) as u8);
    tag.push((n & 0x7F) as u8);
    tag.extend_from_slice(&body);
    let meta = read_tags(dsf_with_tail(108, &id3_chunk(&tag)), "dsf");
    assert_eq!(meta.title.as_deref(), Some("Blue"));
}

#[test]
fn dsf_tags_v24_synchsafe_795() {
    let tag = id3_tag(
        4,
        0,
        &[id3v24_frame(b"TIT2", "Blue"), id3v24_frame(b"TDRC", "1971")],
    );
    let meta = read_tags(dsf_with_tail(108, &id3_chunk(&tag)), "dsf");
    assert_eq!(meta.title.as_deref(), Some("Blue"));
    assert_eq!(meta.year, Some(1971));
}

#[test]
fn dsf_tags_v22_ignore_795() {
    let tag = id3_tag(2, 0, &[id3v23_frame(b"TIT2", "Blue")]);
    let meta = read_tags(dsf_with_tail(108, &id3_chunk(&tag)), "dsf");
    assert_eq!(meta.title, None);
}

#[test]
fn dsf_tags_tailles_corumpus_795() {
    // tag size beyond the file: clamped, no panic, frame still read
    let mut tag = id3v23_tag(&[id3v23_frame(b"TIT2", "Blue")]);
    tag[6] = 0x7F;
    tag[7] = 0x7F;
    tag[8] = 0x7F;
    tag[9] = 0x7F;
    let meta = read_tags(dsf_with_tail(108, &id3_chunk(&tag)), "dsf");
    assert_eq!(meta.title.as_deref(), Some("Blue"));
    // frame size beyond the body: clamped to the available bytes
    // (best-effort read, no panic)
    let mut f = id3v23_frame(b"TIT2", "Blue");
    f[4] = 0x7F; // huge v2.3 frame size
    f[5] = 0x7F;
    f[6] = 0x7F;
    f[7] = 0x7F;
    let tag = id3v23_tag(&[f]);
    let meta = read_tags(dsf_with_tail(108, &id3_chunk(&tag)), "dsf");
    assert_eq!(meta.title.as_deref(), Some("Blue"));
    // zero-size frame: loop must stop
    let mut zf = Vec::new();
    zf.extend_from_slice(b"TIT2");
    zf.extend_from_slice(&0u32.to_be_bytes());
    zf.extend_from_slice(&[0u8, 0u8]);
    let tag = id3v23_tag(&[zf]);
    let meta = read_tags(dsf_with_tail(108, &id3_chunk(&tag)), "dsf");
    assert_eq!(meta.title, None);
}

#[test]
fn dsf_tags_frame_vide_795() {
    // text frame with only the encoding byte: decodes to empty -> not applied
    let tag = id3v23_tag(&[id3_frame_raw(b"TIT2", 0x03, &[])]);
    let meta = read_tags(dsf_with_tail(108, &id3_chunk(&tag)), "dsf");
    assert_eq!(meta.title, None);
    // unknown encoding byte: ignored
    let tag = id3v23_tag(&[id3_frame_raw(b"TIT2", 0x07, b"Blue")]);
    let meta = read_tags(dsf_with_tail(108, &id3_chunk(&tag)), "dsf");
    assert_eq!(meta.title, None);
}

/// Minimal DFF (FRM8 + PROP + DSD data), optionally followed by extra chunks.
fn dff_bytes(extra: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"FRM8");
    b.extend_from_slice(&0u64.to_be_bytes()); // form size (ignored)
    b.extend_from_slice(b"DSD ");
    let mut prop = Vec::new();
    prop.extend_from_slice(b"SND ");
    prop.extend_from_slice(b"FS  ");
    prop.extend_from_slice(&4u64.to_be_bytes());
    prop.extend_from_slice(&2_822_400u32.to_be_bytes());
    prop.extend_from_slice(b"CHNL");
    prop.extend_from_slice(&4u64.to_be_bytes());
    prop.extend_from_slice(&2u16.to_be_bytes()); // channels
    prop.extend_from_slice(&[1u8, 2u8]); // channel ids
    b.extend_from_slice(b"PROP");
    b.extend_from_slice(&(prop.len() as u64).to_be_bytes());
    b.extend_from_slice(&prop);
    b.extend_from_slice(b"DSD ");
    b.extend_from_slice(&16u64.to_be_bytes());
    b.extend_from_slice(&[0x81u8; 16]);
    b.extend_from_slice(extra);
    b
}

#[test]
fn dff_tags_sans_id3_795() {
    // DFF without any ID3 chunk: walk reaches EOF, default meta
    let meta = read_tags(Cursor::new(dff_bytes(&[])), "dff");
    assert_eq!(meta.title, None);
}

#[test]
fn dff_tags_chunk_impair_avant_id3_795() {
    // odd-sized JUNK chunk before the ID3 chunk: the pad byte must be skipped
    let tag = id3v23_tag(&[id3v23_frame(b"TIT2", "Blue")]);
    let mut extra = Vec::new();
    extra.extend_from_slice(b"JUNK");
    extra.extend_from_slice(&3u64.to_be_bytes()); // odd body size
    extra.extend_from_slice(&[1u8, 2, 3]);
    extra.push(0u8); // pad byte
    extra.extend_from_slice(b"ID3 ");
    extra.extend_from_slice(&(tag.len() as u64).to_be_bytes());
    extra.extend_from_slice(&tag);
    let meta = read_tags(Cursor::new(dff_bytes(&extra)), "dff");
    assert_eq!(meta.title.as_deref(), Some("Blue"));
}

#[test]
fn dff_tags_chunk_taille_zero_795() {
    // zero-size chunk before ID3: the walk stops, default meta
    let tag = id3v23_tag(&[id3v23_frame(b"TIT2", "Blue")]);
    let mut extra = Vec::new();
    extra.extend_from_slice(b"JUNK");
    extra.extend_from_slice(&0u64.to_be_bytes());
    extra.extend_from_slice(b"ID3 ");
    extra.extend_from_slice(&(tag.len() as u64).to_be_bytes());
    extra.extend_from_slice(&tag);
    let meta = read_tags(Cursor::new(dff_bytes(&extra)), "dff");
    assert_eq!(meta.title, None);
}
