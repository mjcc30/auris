//! Output stream kept open between tracks and after a stop: opening or closing
//! a USB DAC is heard as a click, even with digital silence (#815).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};

use super::Cons;
use crate::decoder::OutputSpec;

/// Linux only: other systems mix the sound themselves, and a stream that never
/// stops would keep the computer awake.
pub(super) const KEEP_OPEN: bool = cfg!(target_os = "linux");

const PENDING_RINGS: usize = 4;

/// Engine side: hands the ring of the next track to the open stream.
pub(super) struct LiveStream {
    format: (u32, usize, bool),
    /// `dsd_mode = native` was asked when the stream was opened.
    dsd_native: bool,
    next: HeapProd<Cons>,
    retired: HeapCons<Cons>,
    /// Set by the audio thread when the device is gone.
    pub(super) dead: Arc<AtomicBool>,
}

/// Audio side: the ring being played.
pub(super) struct RingSlot {
    current: Cons,
    next: HeapCons<Cons>,
    retired: HeapProd<Cons>,
}

fn format_of(spec: &OutputSpec) -> (u32, usize, bool) {
    (spec.rate, usize::from(spec.channels), spec.is_dsd_dop)
}

pub(super) fn live_stream(
    spec: &OutputSpec,
    dsd_native: bool,
    cons: Cons,
) -> (LiveStream, RingSlot) {
    let (next_tx, next_rx) = HeapRb::new(PENDING_RINGS).split();
    let (retired_tx, retired_rx) = HeapRb::new(PENDING_RINGS).split();
    (
        LiveStream {
            format: format_of(spec),
            dsd_native,
            next: next_tx,
            retired: retired_rx,
            dead: Arc::default(),
        },
        RingSlot {
            current: cons,
            next: next_rx,
            retired: retired_tx,
        },
    )
}

impl LiveStream {
    /// Plays `cons` on the open stream, or gives it back when the stream
    /// cannot carry this format and has to be reopened.
    pub(super) fn feed(
        &mut self,
        spec: &OutputSpec,
        dsd_native: bool,
        cons: Cons,
    ) -> Result<(), Cons> {
        self.retired.clear(); // freed here, never on the audio thread
        if self.dead.load(Ordering::Relaxed)
            || self.format != format_of(spec)
            || (spec.is_dsd_dop && self.dsd_native != dsd_native)
        {
            return Err(cons);
        }
        self.next.try_push(cons)
    }
}

impl RingSlot {
    /// Ring to play now. Real-time safe: no allocation, no free, no lock.
    pub(super) fn ring(&mut self) -> &mut Cons {
        if !self.retired.is_full()
            && let Some(next) = self.next.try_pop()
        {
            let old = std::mem::replace(&mut self.current, next);
            let _ = self.retired.try_push(old);
        }
        &mut self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::{Chunk, ChunkData};
    use crate::output::make_ring;

    fn spec(rate: u32, is_dsd_dop: bool) -> OutputSpec {
        OutputSpec {
            rate,
            channels: 2,
            bits: 24,
            is_dsd_dop,
        }
    }

    /// A ring holding one chunk tagged `generation`.
    fn ring(generation: u64) -> Cons {
        let (mut prod, cons) = make_ring(2);
        let data = ChunkData::F32(vec![0.0; 2]);
        assert!(prod.try_push(Chunk { generation, data }).is_ok());
        cons
    }

    #[test]
    fn the_next_track_plays_on_the_open_stream_815() {
        let (mut live, mut slot) = live_stream(&spec(44_100, false), false, ring(1));
        assert_eq!(slot.ring().try_pop().unwrap().generation, 1);
        for track in 2..20 {
            assert!(live.feed(&spec(44_100, false), false, ring(track)).is_ok());
            let (popped, allocs, frees) =
                crate::test_alloc::count_heap_ops(|| slot.ring().try_peek().unwrap().generation);
            assert_eq!((popped, allocs, frees), (track, 0, 0));
        }
    }

    #[test]
    fn another_format_or_a_lost_dac_needs_a_new_stream_815() {
        let (mut live, _slot) = live_stream(&spec(44_100, false), false, ring(1));
        assert!(live.feed(&spec(96_000, false), false, ring(2)).is_err());
        assert!(live.feed(&spec(44_100, true), false, ring(2)).is_err());
        assert!(live.feed(&spec(44_100, false), true, ring(2)).is_ok());
        live.dead.store(true, Ordering::Relaxed);
        assert!(live.feed(&spec(44_100, false), false, ring(3)).is_err());

        let (mut dsd, _slot) = live_stream(&spec(176_400, true), false, ring(1));
        assert!(dsd.feed(&spec(176_400, true), true, ring(2)).is_err());
    }
}
