//! Regression #605: switching EQ settings must build the biquad chain on the
//! engine thread, never inside the real-time audio callback (0 allocations and
//! 0 deallocations on the audio thread during an EQ hot-swap).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use auris_player::eq::{Biquad, EQ_BAND_Q, EqBandParams, EqConfig, EqProcessor};

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    static DEALLOCS: Cell<usize> = const { Cell::new(0) };
}

struct CountingAlloc;

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        COUNTING.with(|c| {
            if c.get() {
                ALLOCS.with(|a| a.set(a.get() + 1));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        COUNTING.with(|c| {
            if c.get() {
                DEALLOCS.with(|d| d.set(d.get() + 1));
            }
        });
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn count_heap_ops<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
    ALLOCS.with(|a| a.set(0));
    DEALLOCS.with(|d| d.set(0));
    COUNTING.with(|c| c.set(true));
    let out = f();
    COUNTING.with(|c| c.set(false));
    let a = ALLOCS.with(Cell::get);
    let d = DEALLOCS.with(Cell::get);
    (out, a, d)
}

#[test]
fn eq_change_in_callback_performs_zero_heap_allocations_605() {
    let sr = 44_100u32;
    let mut cfg = EqConfig::for_stream(
        true,
        vec![EqBandParams {
            freq_hz: 1000,
            gain_db: 6.0,
        }],
        sr,
        2,
    );
    assert!(!cfg.is_flat());
    let mut proc = EqProcessor::new();
    let (y1, a1, d1) = count_heap_ops(|| {
        proc.sync(&mut cfg);
        proc.process(0, 0.5)
    });
    assert!((y1 - 0.5).abs() > 1e-3);
    assert_eq!(a1, 0, "initial EQ sync allocated {a1} times");
    assert_eq!(d1, 0, "initial EQ sync deallocated {d1} times");

    // Hot-update EQ to -6 dB on the engine thread before the audio callback runs.
    cfg.set_params(
        true,
        vec![EqBandParams {
            freq_hz: 1000,
            gain_db: -6.0,
        }],
    );
    assert!(!cfg.is_flat());

    let (y2, allocs, deallocs) = count_heap_ops(|| {
        proc.sync(&mut cfg);
        proc.process(0, 0.5)
    });
    let expected = Biquad::peaking(1000.0, -6.0, EQ_BAND_Q, sr as f32).b0 * 0.5;
    assert!((y2 - expected).abs() < 1e-6);
    assert_eq!(
        allocs, 0,
        "EQ hot-swap in audio callback allocated {allocs} times"
    );
    assert_eq!(
        deallocs, 0,
        "EQ hot-swap in audio callback deallocated {deallocs} times"
    );

    // Hot-update EQ to flat (0 dB) and then disabled: still 0 allocs / 0 deallocs.
    cfg.set_params(
        true,
        vec![EqBandParams {
            freq_hz: 1000,
            gain_db: 0.0,
        }],
    );
    assert!(cfg.is_flat());
    let (y3, a3, d3) = count_heap_ops(|| {
        proc.sync(&mut cfg);
        proc.process(0, 0.5)
    });
    assert_eq!(y3, 0.5);
    assert_eq!(a3, 0, "flat EQ hot-swap allocated {a3} times");
    assert_eq!(d3, 0, "flat EQ hot-swap deallocated {d3} times");

    cfg.set_enabled(false);
    assert!(cfg.is_flat());
    let (y4, a4, d4) = count_heap_ops(|| {
        proc.sync(&mut cfg);
        proc.process(0, 0.5)
    });
    assert_eq!(y4, 0.5);
    assert_eq!(a4, 0, "disable EQ hot-swap allocated {a4} times");
    assert_eq!(d4, 0, "disable EQ hot-swap deallocated {d4} times");
}
