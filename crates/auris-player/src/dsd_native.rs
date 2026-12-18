//! Native DSD reordering for ALSA `DSD_U32_BE`: raw DSD bits, never DoP.
//!
//! One output word = 4 consecutive DSD bytes of ONE channel, big-endian,
//! oldest bit in bit 7 of the first byte (MSB-first). A frame is the words of
//! every channel in order: `[ch0 b0..b3][ch1 b0..b3]...`.
//! DFF is already MSB-first and byte-interleaved; DSF is LSB-first and stored
//! in per-channel blocks, so each byte is bit-reversed. Pure, no allocation:
//! the caller owns both buffers (safe in the real-time path).

/// Bytes per output word (one channel).
const WORD: usize = 4;

/// Valid arguments, else `None`: `out` must hold at least the input length.
fn check(src: &[u8], channels: usize, out: &[u8]) -> Option<()> {
    (channels > 0 && out.len() >= src.len()).then_some(())
}

/// DFF (byte-interleaved, MSB-first) -> `DSD_U32_BE`. Packs whole groups of
/// 4 bytes per channel and returns the bytes written; a trailing partial
/// group is left to the caller. `None` on invalid arguments.
// shortcut: no raw file -> native path yet (the output unwraps DoP with
// `pack_dop`); wire it or drop this once the DFF parser is fixed.
#[allow(dead_code)]
pub fn pack_dff(src: &[u8], channels: usize, out: &mut [u8]) -> Option<usize> {
    check(src, channels, out)?;
    let group = WORD * channels;
    let n = src.len() / group * group;
    for (s, o) in src[..n]
        .chunks_exact(group)
        .zip(out.chunks_exact_mut(group))
    {
        for ch in 0..channels {
            for k in 0..WORD {
                o[ch * WORD + k] = s[k * channels + ch];
            }
        }
    }
    Some(n)
}

/// DoP (interleaved 24-bit words from `dsd::DsdDecoder`) -> `DSD_U32_BE`.
/// A DoP frame carries 2 DSD bytes per channel, oldest in bits 15..8, so two
/// frames give one output word per channel. Packs whole frame pairs and
/// returns the DoP samples consumed (bytes written = 2 x that); a trailing
/// odd frame is left to the caller. `None` on invalid arguments.
pub fn pack_dop(dop: &[i32], channels: usize, out: &mut [u8]) -> Option<usize> {
    let pair = 2 * channels;
    let n = dop.len().checked_div(pair)? * pair;
    if out.len() < n * 2 {
        return None;
    }
    for (s, o) in dop[..n]
        .chunks_exact(pair)
        .zip(out.chunks_exact_mut(WORD * channels))
    {
        for ch in 0..channels {
            let (a, b) = (s[ch], s[channels + ch]);
            o[ch * WORD..(ch + 1) * WORD].copy_from_slice(&[
                (a >> 8) as u8,
                a as u8,
                (b >> 8) as u8,
                b as u8,
            ]);
        }
    }
    Some(n)
}

/// DSF (`channels` blocks of `block_bytes`, LSB-first) -> `DSD_U32_BE`.
/// `src` holds whole blocks; `block_bytes` must be a multiple of 4. Returns
/// the bytes written. `None` on invalid arguments or a partial block.
/// Also the reference `pack_dop` is checked against (bit-perfect test).
#[allow(dead_code)] // same shortcut as `pack_dff`
pub fn pack_dsf(src: &[u8], channels: usize, block_bytes: usize, out: &mut [u8]) -> Option<usize> {
    check(src, channels, out)?;
    if block_bytes == 0
        || !block_bytes.is_multiple_of(WORD)
        || !src.len().is_multiple_of(block_bytes * channels)
    {
        return None;
    }
    for (s, o) in src
        .chunks_exact(block_bytes * channels)
        .zip(out.chunks_exact_mut(block_bytes * channels))
    {
        for ch in 0..channels {
            let blk = &s[ch * block_bytes..(ch + 1) * block_bytes];
            for (g, word) in blk.as_chunks::<WORD>().0.iter().enumerate() {
                let dst = (g * channels + ch) * WORD;
                for k in 0..WORD {
                    o[dst + k] = word[k].reverse_bits();
                }
            }
        }
    }
    Some(src.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dff_stereo_regroupe_4_octets_par_canal() {
        // frames: (L0,R0)(L1,R1)(L2,R2)(L3,R3)
        let src = [0x10, 0x20, 0x11, 0x21, 0x12, 0x22, 0x13, 0x23];
        let mut out = [0u8; 8];
        assert_eq!(pack_dff(&src, 2, &mut out), Some(8));
        assert_eq!(out, [0x10, 0x11, 0x12, 0x13, 0x20, 0x21, 0x22, 0x23]);
    }

    #[test]
    fn dff_garde_les_bits_msb_first_et_ignore_le_reste() {
        let src = [0x80, 0x01, 0x02, 0x03, 0xFF]; // mono, 5 bytes
        let mut out = [0u8; 5];
        assert_eq!(pack_dff(&src, 1, &mut out), Some(4));
        assert_eq!(out[..4], [0x80, 0x01, 0x02, 0x03]);
    }

    #[test]
    fn dsf_inverse_les_bits_et_entrelace_les_blocs() {
        // 2 channels, blocks of 4 bytes: L block then R block
        let src = [0x01, 0x02, 0x80, 0xF0, 0x0F, 0x00, 0x40, 0xFF];
        let mut out = [0u8; 8];
        assert_eq!(pack_dsf(&src, 2, 4, &mut out), Some(8));
        assert_eq!(out, [0x80, 0x40, 0x01, 0x0F, 0xF0, 0x00, 0x02, 0xFF]);
    }

    #[test]
    fn dsf_deux_groupes_par_bloc_gardent_lordre_temporel() {
        // 2 channels, block 8: L = 0..8 words, R = reversed marker bytes
        let mut src = [0u8; 16];
        src[..8].copy_from_slice(&[1, 0, 0, 0, 2, 0, 0, 0]);
        src[8..].copy_from_slice(&[0, 0, 0, 3, 0, 0, 0, 4]);
        let mut out = [0u8; 16];
        pack_dsf(&src, 2, 8, &mut out).unwrap();
        // L word0, R word0, L word1, R word1
        assert_eq!(out[0], 0x80);
        assert_eq!(out[7], 0xC0);
        assert_eq!(out[8], 0x40);
        assert_eq!(out[15], 0x20);
    }

    #[test]
    fn dop_deux_trames_donnent_un_mot_par_canal() {
        // frame 0 then frame 1, L/R: marker in bits 23..16, DSD bytes below
        let dop = [
            0x05_A1B2, 0x05_C1D2, 0xFA_A3B4, 0xFA_C3D4, // pair
            0x05_EEEE, 0x05_FFFF, // trailing odd frame, left to the caller
        ];
        let mut out = [0u8; 12];
        assert_eq!(pack_dop(&dop, 2, &mut out), Some(4));
        assert_eq!(out[..8], [0xA1, 0xB2, 0xA3, 0xB4, 0xC1, 0xD2, 0xC3, 0xD4]);
        assert_eq!(out[8..], [0; 4]);
        assert_eq!(pack_dop(&dop, 0, &mut out), None);
        assert_eq!(pack_dop(&dop[..4], 2, &mut out[..7]), None);
    }

    #[test]
    fn dsf_decode_puis_dop_vers_natif_egale_le_reordonnancement_brut_756() {
        // Native output unwraps the DoP stream: decoder -> DoP -> DSD_U32_BE
        // must equal the direct reordering of the raw file bytes (bit-perfect).
        use crate::decoder::{ChunkData, Decoder, TrackMeta};
        let ch0 = [0x81u8, 0x02, 0xFF, 0x00, 0x55, 0xAA, 0x0F, 0xF0];
        let ch1 = [0x01u8, 0x80, 0x00, 0xFF, 0x33, 0xCC, 0xF0, 0x0F];
        let file = crate::dsd::tests::make_dsf(&ch0, &ch1);
        let mut dec = crate::dsd::DsdDecoder::new(Box::new(file), TrackMeta::default()).unwrap();
        let mut dop = Vec::new();
        while let Some(ChunkData::I24Dop(v)) = dec.next_chunk(500).unwrap() {
            dop.extend(v);
        }
        let mut via_dop = [0u8; 16];
        assert_eq!(pack_dop(&dop, 2, &mut via_dop), Some(dop.len()));
        let mut direct = [0u8; 16];
        pack_dsf(&[ch0, ch1].concat(), 2, 8, &mut direct).unwrap();
        assert_eq!(via_dop, direct);
    }

    #[test]
    fn arguments_invalides_refuses() {
        let mut out = [0u8; 8];
        assert_eq!(pack_dff(&[0; 8], 0, &mut out), None);
        assert_eq!(pack_dff(&[0; 8], 2, &mut out[..4]), None);
        assert_eq!(pack_dsf(&[0; 8], 2, 3, &mut out), None);
        assert_eq!(pack_dsf(&[0; 6], 2, 4, &mut out), None);
    }

    #[test]
    fn aucune_allocation_dans_le_chemin_chaud() {
        let src = [0xA5u8; 4096];
        let mut out = [0u8; 4096];
        let (_, allocs, _) = crate::test_alloc::count_heap_ops(|| {
            pack_dff(&src, 2, &mut out);
            pack_dsf(&src, 2, 1024, &mut out);
            pack_dop(&[0x05_0000; 1024], 2, &mut out);
        });
        assert_eq!(allocs, 0);
    }
}
