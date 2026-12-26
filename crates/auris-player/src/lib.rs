//! Auris playback engine: PCM decoding (symphonia) + DSD (DSF/DFF -> DoP),
//! cross-platform output via cpal (ALSA / CoreAudio / WASAPI).

pub mod automix;
pub mod camilla;
pub mod decoder;
mod device_watch;
pub mod dsd;
// only the Linux ALSA output uses it (#756)
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod dsd_native;
pub mod dsd_pcm;
mod dsp;
pub mod engine;
pub mod eq;
pub mod ffmpeg;
pub mod karaoke;
mod lock;
pub mod loudness;
pub mod mixer;
pub mod output;
pub mod queue;
pub mod queue_store;
mod replay_gain;
pub(crate) mod shuffle;
mod spec_format;
mod stall;
mod track_meta;
pub mod wasapi_dop;
pub mod wasapi_exclusive;
mod year;

pub use camilla::{
    OutputChoice as CamillaOutputChoice, probe as camilla_probe,
    probe_blocking as camilla_probe_blocking, resolve_output as camilla_resolve_output,
    select_profile as camilla_select_profile,
    select_profile_blocking as camilla_select_profile_blocking,
};
pub use decoder::{
    Chunk, ChunkData, Decoder, OutputSpec, TrackMeta, open_decoder, open_decoder_with_path,
    probe_meta, probe_meta_with_path,
};
pub use engine::{Command, PlayerEngine, Reorder, WorkerMsg};
pub use eq::{Biquad, EqBandParams, EqChain, EqConfig, EqProcessor};
pub use ffmpeg::SharedReader;
pub use karaoke::{KaraokeCfg, karaoke_pair, reduce_vocals};
pub use loudness::{LoudnessMeter, gain_for_target};
pub use mixer::{MixerCmd, MixerHandle, spawn_mixer};
pub use output::{AudioOutput, resolve_device_name};
pub use wasapi_dop::{
    MixFormat, all_mix_formats, device_mix_format, dop_default_format_bytes, ensure_dop_carrier,
};
pub use wasapi_exclusive::{
    DeviceFormat, ExclusiveStream, probe_any as wasapi_exclusive_supported,
};

#[cfg(test)]
pub(crate) mod test_alloc {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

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

    /// Runs `f` and returns `(result, alloc_count, dealloc_count)` on the current thread.
    pub(crate) fn count_heap_ops<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
        ALLOCS.with(|a| a.set(0));
        DEALLOCS.with(|d| d.set(0));
        COUNTING.with(|c| c.set(true));
        let out = f();
        COUNTING.with(|c| c.set(false));
        let a = ALLOCS.with(Cell::get);
        let d = DEALLOCS.with(Cell::get);
        (out, a, d)
    }
}
