//! PCM files decoded by symphonia.

use std::io::{Read, Seek, SeekFrom};

use auris_core::{AudioFormat, AurisError, Codec, Result};
use auris_sources::SeekRead;
use symphonia::core::codecs::audio::{AudioDecoder as SymDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::{Hint, Probe};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;

use super::{ChunkData, Decoder, OutputSpec, TrackMeta, read_metadata};

/// Adapter SeekRead -> symphonia MediaSource.
struct MsWrapper<R: SeekRead> {
    inner: R,
    byte_len: Option<u64>,
}

impl<R: SeekRead> MsWrapper<R> {
    fn new(mut inner: R) -> Self {
        // Stream size via seek end (some demuxers, e.g. CAF, need it).
        let byte_len = inner
            .seek(SeekFrom::End(0))
            .ok()
            .filter(|&end| inner.seek(SeekFrom::Start(0)).ok() == Some(0) && end > 0);
        MsWrapper { inner, byte_len }
    }
}

impl<R: SeekRead> Read for MsWrapper<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}
impl<R: SeekRead> Seek for MsWrapper<R> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}
impl<R: SeekRead> MediaSource for MsWrapper<R> {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        self.byte_len
    }
}

/// Bit depth written in the ALAC decoder configuration (#1089): no container
/// gives it (MP4 gives none, CAF gives 0).
fn alac_depth(mut config: &[u8]) -> Option<u8> {
    // QuickTime may put a `frma` and an `alac` atom header before it.
    for atom in [b"frma", b"alac"] {
        if config.get(4..8) == Some(&atom[..]) {
            config = config.get(12..)?;
        }
    }
    // frame length (4 bytes), compatible version (1 byte), bit depth (1 byte)
    config
        .get(5)
        .copied()
        .filter(|bits| (1..=32).contains(bits))
}

/// Symphonia PCM decoder.
pub(super) struct PcmDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn SymDecoder>,
    track_id: u32,
    spec: OutputSpec,
    duration: Option<f64>,
    meta: TrackMeta,
}

impl PcmDecoder {
    pub(super) fn new(reader: Box<dyn SeekRead>, ext: &str) -> Result<Self> {
        let mss = MediaSourceStream::new(Box::new(MsWrapper::new(reader)), Default::default());
        let mut hint = Hint::new();
        if !ext.is_empty() {
            hint.with_extension(ext);
        }
        let fmt_opts: FormatOptions = Default::default();
        let meta_opts: MetadataOptions = Default::default();
        // Custom registries: symphonia default formats/codecs + WavPack (.wv),
        // missing from symphonia 0.6's "all-*" features (external crate compatible 0.6).
        let mut probe = Probe::default();
        symphonia::default::register_enabled_formats(&mut probe);
        probe.register_format::<symphonia_codec_wavpack::WavPackReader>();
        let mut codecs = CodecRegistry::default();
        symphonia::default::register_enabled_codecs(&mut codecs);
        codecs.register_audio_decoder::<symphonia_codec_wavpack::WavPackDecoder>();
        let mut format = probe
            .probe(&hint, mss, fmt_opts, meta_opts)
            .map_err(|e| AurisError::UnsupportedFormat(format!("{e}")))?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| AurisError::UnsupportedFormat("pas de piste audio".into()))?;
        let dec_opts: AudioDecoderOptions = Default::default();
        let codec_params = track
            .codec_params
            .as_ref()
            .and_then(|c| c.audio())
            .ok_or_else(|| AurisError::UnsupportedFormat("codec sans parametres audio".into()))?;
        let decoder = codecs
            .make_audio_decoder(codec_params, &dec_opts)
            .map_err(|e| AurisError::UnsupportedFormat(format!("codec non supporte: {e}")))?;
        let track_id = track.id;
        let rate = codec_params.sample_rate.unwrap_or(44100);
        let channels = codec_params
            .channels
            .as_ref()
            .map(|c| c.count() as u8)
            .unwrap_or(2);
        let duration = track
            .duration
            .and_then(|d| track.time_base.and_then(|tb| tb.calc_duration(d)))
            .map(|t| t.as_nanos() as f64 / 1e9);
        let alac = codec_params.codec == symphonia::core::codecs::audio::well_known::CODEC_ID_ALAC;
        let bits = codec_params
            .extra_data
            .as_deref()
            .filter(|_| alac)
            .and_then(alac_depth)
            .or(codec_params.bits_per_sample.map(|b| b as u8))
            .unwrap_or(16);
        let format_info = AudioFormat::Pcm {
            sample_rate: rate,
            bits,
            channels,
            // .m4a/.mp4 hold AAC or ALAC: the codec id decides.
            codec: Codec::from_extension(ext).or(match codec_params.codec {
                symphonia::core::codecs::audio::well_known::CODEC_ID_ALAC => Some(Codec::Alac),
                symphonia::core::codecs::audio::well_known::CODEC_ID_AAC => Some(Codec::Aac),
                _ => None,
            }),
        };
        let mut meta = read_metadata(format.as_mut());
        meta.duration_secs = meta.duration_secs.or(duration);
        meta.format = Some(format_info);
        Ok(PcmDecoder {
            format,
            decoder,
            track_id,
            spec: OutputSpec {
                rate,
                channels,
                bits,
                is_dsd_dop: false,
            },
            duration,
            meta,
        })
    }
}

impl Decoder for PcmDecoder {
    fn spec(&self) -> OutputSpec {
        self.spec
    }
    fn duration_secs(&self) -> Option<f64> {
        self.duration
    }
    fn meta(&self) -> &TrackMeta {
        &self.meta
    }

    fn next_chunk(&mut self, max_frames: usize) -> Result<Option<ChunkData>> {
        let channels = self.spec.channels as usize;
        loop {
            match self.format.next_packet() {
                Ok(Some(packet)) => {
                    if packet.track_id != self.track_id {
                        continue;
                    }
                    match self.decoder.decode(&packet) {
                        Ok(buf) => {
                            let n = buf.samples_interleaved();
                            if n == 0 {
                                continue;
                            }
                            let mut v = vec![0f32; n];
                            buf.copy_to_slice_interleaved(&mut v);
                            // Caps the chunk size
                            let max_samples = max_frames.max(1) * channels;
                            if v.len() > max_samples {
                                v.truncate(max_samples);
                            }
                            // updates the spec if the decoder changes rate/channels
                            let spec = buf.spec();
                            if spec.rate() != self.spec.rate
                                || spec.channels().count() as u8 != self.spec.channels
                            {
                                self.spec.rate = spec.rate();
                                self.spec.channels = spec.channels().count() as u8;
                            }
                            return Ok(Some(ChunkData::F32(v)));
                        }
                        Err(SymError::DecodeError(m)) => {
                            tracing::debug!("pcm: decode error: {m}");
                            continue;
                        }
                        Err(SymError::ResetRequired) => {
                            self.decoder.reset();
                            continue;
                        }
                        Err(e) => return Err(AurisError::Decode(e.to_string())),
                    }
                }
                Ok(None) => {
                    tracing::debug!("pcm: next_packet -> None (fin de conteneur)");
                    return Ok(None);
                }
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return packet_error(e),
            }
        }
    }

    fn seek(&mut self, secs: f64) -> Result<()> {
        let time = Time::try_from_secs_f64(secs)
            .ok_or_else(|| AurisError::Decode("seek hors limites".into()))?;
        self.format
            .seek(
                SeekMode::Coarse,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|e| AurisError::Decode(format!("seek: {e}")))?;
        self.decoder.reset();
        Ok(())
    }
}

/// Turns a symphonia packet error into a chunk result. An I/O error
/// of the stream (NAS off, cable pulled, SMB/HTTP timeout...) is fatal and
/// propagates to the engine (error message + fallback) instead of ending the track
/// in silence — except the unexpected EOF, which is a normal container end.
/// Other demux errors (corrupt packet...) mark the end of the
/// track as before.
fn packet_error(e: SymError) -> Result<Option<ChunkData>> {
    match e {
        SymError::IoError(io) if io.kind() != std::io::ErrorKind::UnexpectedEof => {
            tracing::warn!("pcm: erreur de lecture du flux: {io}");
            Err(AurisError::Decode(format!("lecture du flux: {io}")))
        }
        other => {
            tracing::debug!("pcm: next_packet erreur: {other}");
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alac_depth_is_read_with_or_without_atom_headers_1089() {
        // 4096 frames per packet, version 0, 24 bits, then the rest of the 24 bytes
        let mut config = vec![0, 0, 16, 0, 0, 24];
        config.resize(24, 0);
        assert_eq!(alac_depth(&config), Some(24));
        let mut wrapped = b"\0\0\0\x0cfrmaalac\0\0\0\x24alac\0\0\0\0".to_vec();
        wrapped.extend_from_slice(&config);
        assert_eq!(alac_depth(&wrapped), Some(24));
        // too short or impossible: nothing is made up
        assert_eq!(alac_depth(&config[..5]), None);
        assert_eq!(alac_depth(&wrapped[..10]), None);
        config[5] = 0;
        assert_eq!(alac_depth(&config), None);
    }

    #[test]
    fn erreur_io_reseau_est_fatale_mais_pas_l_eof() {
        // NAS unreachable during playback -> the error propagates (no
        // silent end of track that would make it look like the song is over).
        let e = SymError::IoError(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "NAS injoignable",
        ));
        assert!(packet_error(e).is_err());
        // unexpected EOF = normal container end.
        let e = SymError::IoError(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "eof",
        ));
        assert!(matches!(packet_error(e), Ok(None)));
        // corrupt packet = end of track, as before.
        assert!(matches!(
            packet_error(SymError::DecodeError("corrompu")),
            Ok(None)
        ));
    }
}
