//! Auris playback engine: PCM decoding (symphonia) + DSD (DSF/DFF -> DoP),
//! cross-platform output via cpal (ALSA / CoreAudio / WASAPI).

pub mod automix;
pub mod camilla;
pub mod decoder;
pub mod dsd;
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
mod stall;
pub mod wasapi_dop;
pub mod wasapi_exclusive;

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
pub use engine::{Command, PlayerEngine, WorkerMsg};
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
