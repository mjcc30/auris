use std::sync::atomic::AtomicU64;

use ringbuf::traits::Producer;

use super::super::{Prod, make_ring};
use super::{DsdFeed, hw_pcm_id};
use crate::decoder::{Chunk, ChunkData};

fn push(prod: &mut Prod, generation: u64, v: Vec<i32>) {
    prod.try_push(Chunk {
        generation,
        data: ChunkData::I24Dop(v),
    })
    .unwrap();
}

#[test]
fn hw_pcm_id_vise_la_carte_sans_plugin() {
    let hw = |s| hw_pcm_id(s);
    assert_eq!(
        hw("front:CARD=ZD3,DEV=0").as_deref(),
        Some("hw:CARD=ZD3,DEV=0")
    );
    assert_eq!(
        hw("sysdefault:CARD=ZD3").as_deref(),
        Some("hw:CARD=ZD3,DEV=0")
    );
    assert_eq!(
        hw("hw:CARD=ZD3,DEV=1").as_deref(),
        Some("hw:CARD=ZD3,DEV=1")
    );
    assert_eq!(hw("plughw:1,0").as_deref(), Some("hw:CARD=1,DEV=0"));
    assert_eq!(hw("default"), None);
    assert_eq!(hw("pipewire"), None);
    assert_eq!(hw("dmix:"), None);
}

#[test]
fn trame_impaire_gardee_pour_la_periode_suivante() {
    // stereo, period of 1 output frame = 2 DoP frames = 4 samples
    let (mut prod, mut cons) = make_ring(4);
    let generation = AtomicU64::new(1);
    let mut feed = DsdFeed::new(2, 1, false);
    let mut out = [0u8; 8];
    // chunk of 3 DoP frames, then 1: the pair straddles the two chunks
    push(
        &mut prod,
        1,
        vec![
            0x05_0102, 0x05_0A0B, 0xFA_0304, 0xFA_0C0D, 0x05_0506, 0x05_0E0F,
        ],
    );
    assert_eq!(feed.fill(&mut out, &mut cons, &generation, false), 2);
    assert_eq!(out, [1, 2, 3, 4, 0x0A, 0x0B, 0x0C, 0x0D]);
    // underrun with the odd frame pending: silence, nothing counted
    assert_eq!(feed.fill(&mut out, &mut cons, &generation, false), 0);
    assert_eq!(out, [0x69; 8]);
    push(&mut prod, 1, vec![0xFA_0708, 0xFA_1011]);
    assert_eq!(feed.fill(&mut out, &mut cons, &generation, false), 2);
    assert_eq!(out, [5, 6, 7, 8, 0x0E, 0x0F, 0x10, 0x11]);
}

#[test]
fn pause_ecrit_du_silence_sans_consommer_et_seek_saute_lancien_flux() {
    let (mut prod, mut cons) = make_ring(4);
    let generation = AtomicU64::new(2);
    let mut feed = DsdFeed::new(1, 1, true);
    let mut out = [0u8; 4];
    push(&mut prod, 1, vec![0x05_EEEE, 0xFA_EEEE]); // before the seek
    push(&mut prod, 2, vec![0x05_0102, 0xFA_0304]);
    assert_eq!(feed.fill(&mut out, &mut cons, &generation, true), 0);
    assert_eq!(out, [0x69; 4]);
    // DSD_U32_LE: the word is byte-reversed
    assert_eq!(feed.fill(&mut out, &mut cons, &generation, false), 2);
    assert_eq!(out, [4, 3, 2, 1]);
}

#[test]
fn le_stereo_inverse_chaque_mot_et_garde_la_fin_du_chunk() {
    // stereo LE, period of 2 output frames = 8 DoP samples; a chunk of 5 DoP
    // frames overflows it, its last frame waits for the next one
    let (mut prod, mut cons) = make_ring(4);
    let generation = AtomicU64::new(1);
    let mut feed = DsdFeed::new(2, 2, true);
    let mut out = [0u8; 16];
    push(
        &mut prod,
        1,
        vec![
            0x05_0102, 0x05_1112, 0xFA_0304, 0xFA_1314, 0x05_0506, 0x05_1516, 0xFA_0708, 0xFA_1718,
            0x05_090A, 0x05_191A,
        ],
    );
    assert_eq!(feed.fill(&mut out, &mut cons, &generation, false), 4);
    assert_eq!(
        out,
        [
            4, 3, 2, 1, 0x14, 0x13, 0x12, 0x11, 8, 7, 6, 5, 0x18, 0x17, 0x16, 0x15
        ]
    );
    assert_eq!(feed.fill(&mut out, &mut cons, &generation, false), 0);
    assert_eq!(out, [0x69; 16]);
    push(&mut prod, 1, vec![0xFA_0B0C, 0xFA_1B1C]);
    assert_eq!(feed.fill(&mut out, &mut cons, &generation, false), 2);
    assert_eq!(out[..8], [0x0C, 0x0B, 0x0A, 0x09, 0x1C, 0x1B, 0x1A, 0x19]);
    assert_eq!(out[8..], [0x69; 8]);
}

#[test]
fn remplissage_sans_allocation() {
    let (mut prod, mut cons) = make_ring(4);
    let generation = AtomicU64::new(1);
    let mut feed = DsdFeed::new(2, 256, false);
    let mut out = vec![0u8; 256 * 2 * 4];
    push(&mut prod, 1, vec![0x05_A5A5; 300 * 2]);
    push(&mut prod, 1, vec![0x05_A5A5; 300 * 2]);
    let (_, allocs, _) = crate::test_alloc::count_heap_ops(|| {
        for _ in 0..4 {
            feed.fill(&mut out, &mut cons, &generation, false);
        }
    });
    assert_eq!(allocs, 0);
}
