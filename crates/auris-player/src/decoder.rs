//! Decoders: PCM via symphonia (FLAC, WAV, AIFF, ALAC, MP3, AAC, MP4, OGG...)
//! and DSD via the dsd module (DSF/DFF -> DoP). The engine consumes `Chunk`s.

use std::io::{Read, Seek, SeekFrom};

use auris_core::{AudioFormat, AurisError, Codec, Result};
use auris_sources::SeekRead;
use symphonia::core::codecs::audio::{AudioDecoder as SymDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::{Hint, Probe};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::{MetadataOptions, StandardTag};
use symphonia::core::units::Time;

use crate::dsd::DsdDecoder;

/// Data of a decoded audio block.
#[derive(Debug)]
pub enum ChunkData {
    /// PCM interleaved f32 (len = frames * channels).
    F32(Vec<f32>),
    /// DoP 24 bits interleaved (i32, low 24 bits significant; len = frames * channels).
    I24Dop(Vec<i32>),
}

impl ChunkData {
    pub fn frames(&self, channels: usize) -> usize {
        let n = match self {
            ChunkData::F32(v) => v.len(),
            ChunkData::I24Dop(v) => v.len(),
        };
        n / channels.max(1)
    }
}

/// A block pushed into the output ring (with generation for seeks).
#[derive(Debug)]
pub struct Chunk {
    pub generation: u64,
    pub data: ChunkData,
}

/// Output spec required for a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputSpec {
    pub rate: u32,
    pub channels: u8,
    /// Bits per sample of the source PCM (16/24/32); 24 for DoP.
    /// Used to pick the bit-perfect container in exclusive WASAPI output.
    pub bits: u8,
    /// true = 24-bit DoP frames (DSD), false = f32 PCM.
    pub is_dsd_dop: bool,
}

/// Metadata extracted from a file.
#[derive(Debug, Clone, Default)]
pub struct TrackMeta {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub duration_secs: Option<f64>,
    pub format: Option<AudioFormat>,
    pub has_cover: bool,
    pub cover: Option<Vec<u8>>,
    /// Embedded lyrics (USLT/LYRICS tag, often in LRC format).
    pub lyrics: Option<String>,
    /// Embedded comment (COMM/COMMENT tag).
    pub comment: Option<String>,
    /// Extended credits (#73): composer, producer, label, publisher, ISRC, copyright.
    pub composer: Option<String>,
    pub producer: Option<String>,
    pub label: Option<String>,
    pub publisher: Option<String>,
    pub isrc: Option<String>,
    pub copyright: Option<String>,
    /// MusicBrainz identifiers (#26): recording (Last.fm scrobble + MB entry),
    /// artist, album, release group.
    pub mb_track_id: Option<String>,
    pub mb_artist_id: Option<String>,
    pub mb_album_id: Option<String>,
    pub mb_release_group_id: Option<String>,
    pub replay_gain: Option<auris_core::ReplayGain>,
}

/// Stream decoder.
pub trait Decoder: Send {
    fn spec(&self) -> OutputSpec;
    fn duration_secs(&self) -> Option<f64>;
    fn meta(&self) -> &TrackMeta;
    /// Next block; None = end of track.
    fn next_chunk(&mut self, max_frames: usize) -> Result<Option<ChunkData>>;
    fn seek(&mut self, secs: f64) -> Result<()>;
}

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

/// Raw f32le interleaved PCM decoder, no container (line-in capture #75).
/// Infinite stream: `duration_secs` = None → the engine switches to "live" mode.
pub struct RawF32Decoder {
    reader: Box<dyn SeekRead>,
    spec: OutputSpec,
    meta: TrackMeta,
}

impl RawF32Decoder {
    pub fn new(reader: Box<dyn SeekRead>, rate: u32, channels: u8, meta: TrackMeta) -> Self {
        RawF32Decoder {
            reader,
            spec: OutputSpec {
                rate,
                channels,
                bits: 32,
                is_dsd_dop: false,
            },
            meta,
        }
    }
}

impl Decoder for RawF32Decoder {
    fn spec(&self) -> OutputSpec {
        self.spec
    }

    fn duration_secs(&self) -> Option<f64> {
        None // live stream
    }

    fn meta(&self) -> &TrackMeta {
        &self.meta
    }

    fn next_chunk(&mut self, max_frames: usize) -> Result<Option<ChunkData>> {
        let channels = self.spec.channels as usize;
        let need = max_frames.max(1) * channels.max(1) * 4;
        let mut buf = vec![0u8; need];
        let mut filled = 0;
        while filled < need {
            match self.reader.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(AurisError::other(format!("lecture flux f32le: {e}"))),
            }
        }
        if filled == 0 {
            return Ok(None);
        }
        let n = filled / 4;
        let mut v = Vec::with_capacity(n);
        for i in 0..n {
            v.push(f32::from_le_bytes(
                buf[i * 4..i * 4 + 4].try_into().unwrap(),
            ));
        }
        Ok(Some(ChunkData::F32(v)))
    }

    fn seek(&mut self, _secs: f64) -> Result<()> {
        // live stream: the seek has no effect (the UI disables it in live mode)
        Ok(())
    }
}

/// Symphonia PCM decoder.
pub struct PcmDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn SymDecoder>,
    track_id: u32,
    spec: OutputSpec,
    duration: Option<f64>,
    meta: TrackMeta,
}

impl PcmDecoder {
    pub fn new(reader: Box<dyn SeekRead>, ext: &str) -> Result<Self> {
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
        let bits = codec_params.bits_per_sample.unwrap_or(16) as u8;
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

/// Extracts the common metadata of a format reader.
pub fn read_metadata(format: &mut dyn FormatReader) -> TrackMeta {
    let mut meta = TrackMeta::default();
    let mut md = format.metadata();
    while let Some(other) = md.pop() {
        // mp3gain writes its gains in an APE tag, next to the ID3 one
        for tag in &other.media.tags {
            crate::replay_gain::read_tag(&mut meta.replay_gain, tag);
        }
    }
    if let Some(rev) = md.current() {
        for tag in &rev.media.tags {
            crate::replay_gain::read_tag(&mut meta.replay_gain, tag);
            let value = tag.raw.value.to_string();
            match &tag.std {
                Some(StandardTag::TrackTitle(v)) => meta.title = Some(v.to_string()),
                Some(StandardTag::Artist(v)) => meta.artist = Some(v.to_string()),
                Some(StandardTag::Album(v)) => meta.album = Some(v.to_string()),
                Some(StandardTag::AlbumArtist(v)) => meta.album_artist = Some(v.to_string()),
                Some(StandardTag::TrackNumber(n)) => meta.track_number = Some(*n as u32),
                Some(StandardTag::DiscNumber(n)) => meta.disc_number = Some(*n as u32),
                Some(StandardTag::ReleaseYear(y)) => meta.year = Some(*y as u32),
                Some(StandardTag::Genre(v)) => meta.genre = Some(v.to_string()),
                Some(StandardTag::Lyrics(v)) => meta.lyrics = Some(v.to_string()),
                Some(StandardTag::Comment(v)) => meta.comment = Some(v.to_string()),
                _ => {
                    // fallback to the raw keys
                    let key = tag.raw.key.to_ascii_uppercase();
                    apply_raw_tag(&mut meta, &key, &value);
                }
            }
        }
        if let Some(visual) = rev.media.visuals.first() {
            meta.has_cover = true;
            meta.cover = Some(visual.data.to_vec());
        }
    }
    meta
}

/// Applies a raw key/value pair to the metadata (ID3, Vorbis,
/// APE... normalized to UPPERCASE). Extracted from `read_metadata` to be tested.
pub fn apply_raw_tag(meta: &mut TrackMeta, key: &str, value: &str) {
    match key {
        "TITLE" | "TIT2" => {
            meta.title.get_or_insert(value.to_string());
        }
        "ARTIST" | "TPE1" => {
            meta.artist.get_or_insert(value.to_string());
        }
        "ALBUM" | "TALB" => {
            meta.album.get_or_insert(value.to_string());
        }
        "ALBUMARTIST" | "TPE2" | "ALBUM ARTIST" => {
            meta.album_artist.get_or_insert(value.to_string());
        }
        "TRACKNUMBER" | "TRCK" | "TRACK" => {
            meta.track_number = value.split('/').next().and_then(|s| s.trim().parse().ok());
        }
        "DISCNUMBER" | "TPOS" | "DISC" => {
            meta.disc_number = value.split('/').next().and_then(|s| s.trim().parse().ok());
        }
        "DATE" | "YEAR" | "TDRC" | "TYER" | "\u{a9}DAY" => {
            meta.year = crate::year::year_of(value).or(meta.year);
        }
        "GENRE" | "TCON" => {
            meta.genre.get_or_insert(value.to_string());
        }
        "USLT" | "LYRICS" | "UNSYNCEDLYRICS" | "SYLT" => {
            meta.lyrics.get_or_insert(value.to_string());
        }
        "COMM" | "COMMENT" => {
            meta.comment.get_or_insert(value.to_string());
        }
        // extended credits (#73)
        "COMPOSER" | "TCOM" | "SONGWRITER" | "WRITER" => {
            meta.composer.get_or_insert(value.to_string());
        }
        "PRODUCER" | "TPE3" => {
            meta.producer.get_or_insert(value.to_string());
        }
        "LABEL" | "RECORDLABEL" | "ORGANIZATION" => {
            meta.label.get_or_insert(value.to_string());
        }
        "PUBLISHER" | "TPUB" => {
            meta.publisher.get_or_insert(value.to_string());
        }
        "ISRC" | "TSRC" => {
            meta.isrc.get_or_insert(value.to_string());
        }
        "COPYRIGHT" | "TCOP" => {
            meta.copyright.get_or_insert(value.to_string());
        }
        // MusicBrainz (#26): vorbis MUSICBRAINZ_* and ID3 TXXX "MusicBrainz …"
        "MUSICBRAINZ_TRACKID" | "MUSICBRAINZ RECORDING ID" => {
            meta.mb_track_id.get_or_insert(value.to_string());
        }
        "MUSICBRAINZ_ARTISTID" | "MUSICBRAINZ ARTIST ID" => {
            meta.mb_artist_id.get_or_insert(value.to_string());
        }
        "MUSICBRAINZ_ALBUMID" | "MUSICBRAINZ ALBUM ID" => {
            meta.mb_album_id.get_or_insert(value.to_string());
        }
        "MUSICBRAINZ_RELEASEGROUPID" | "MUSICBRAINZ RELEASE GROUP ID" => {
            meta.mb_release_group_id.get_or_insert(value.to_string());
        }
        _ => {}
    }
}

/// Opens a decoder suited to the format (DSD if .dsf/.dff, PCM otherwise).
/// PCM: symphonia first, fallback to an ffmpeg process if symphonia
/// doesn't know the format (Opus, WMA, APE...) and ffmpeg is available.
pub fn open_decoder(
    reader: Box<dyn SeekRead>,
    ext: &str,
    meta: TrackMeta,
) -> Result<Box<dyn Decoder>> {
    open_decoder_with_path(reader, ext, meta, None)
}

/// Origin HTTP(S) URL of the reader, when it is a direct stream (live radio /
/// HTTP file): the ffmpeg fallback then probes/decodes the URL directly
/// instead of the pipe (an m3u8 from `pipe:0` cannot resolve its relative
/// segment URLs — HLS radio #245).
fn source_url_of(reader: &dyn auris_sources::SeekRead) -> Option<(String, bool)> {
    if let Some(s) = reader
        .as_any()
        .downcast_ref::<auris_sources::live::LiveStream>()
    {
        return Some((s.url().to_string(), true));
    }
    reader
        .as_any()
        .downcast_ref::<auris_sources::http::HttpFile>()
        .map(|f| (f.url().to_string(), false))
}

fn shared_reader(
    reader: Box<dyn SeekRead>,
    local_path: Option<std::path::PathBuf>,
) -> crate::ffmpeg::SharedReader {
    let url = source_url_of(&*reader);
    let shared = match local_path {
        Some(p) => crate::ffmpeg::SharedReader::with_local_path(reader, p),
        None => crate::ffmpeg::SharedReader::new(reader),
    };
    match url {
        Some((u, live)) => {
            let shared = shared.with_url(u);
            if live { shared.mark_live() } else { shared }
        }
        None => shared,
    }
}

/// Variant of [`open_decoder`] with the local file path (#54):
/// the ffmpeg fallback then reads the file directly (`-i <path>`), which makes
/// the seek native and instant instead of a re-decode from the start.
pub fn open_decoder_with_path(
    reader: Box<dyn SeekRead>,
    ext: &str,
    meta: TrackMeta,
    local_path: Option<std::path::PathBuf>,
) -> Result<Box<dyn Decoder>> {
    let ext = ext.to_ascii_lowercase();
    if ext == "dsf" || ext == "dff" {
        return Ok(Box::new(DsdDecoder::new(reader, meta)?));
    }
    if ext == "f32le" {
        // raw f32le interleaved PCM (line-in capture #75): the spec comes from
        // the stream itself when it carries it, otherwise 44.1 kHz stereo.
        let spec = reader
            .as_any()
            .downcast_ref::<auris_sources::linein::LineInStream>()
            .map(|s| s.spec())
            .unwrap_or((44100, 2));
        return Ok(Box::new(RawF32Decoder::new(reader, spec.0, spec.1, meta)));
    }
    let shared = shared_reader(reader, local_path);
    match PcmDecoder::new(Box::new(shared.clone()), &ext) {
        Ok(d) => Ok(Box::new(d)),
        Err(e) => match crate::ffmpeg::FfmpegDecoder::new(shared) {
            Ok(d) => Ok(Box::new(d)),
            Err(fe) => Err(fallback_error(e, fe)),
        },
    }
}

/// Final fallback error: if ffmpeg is unavailable, we keep the
/// symphonia error while mentioning the fallback; otherwise ffmpeg failed.
fn fallback_error(sym_err: AurisError, ff_err: AurisError) -> AurisError {
    if !crate::ffmpeg::ffmpeg_disponible() {
        AurisError::UnsupportedFormat(format!(
            "{sym_err} (repli ffmpeg indisponible: ffmpeg introuvable, definir AURIS_FFMPEG ou l'installer)"
        ))
    } else {
        ff_err
    }
}

/// Probes a file: metadata + spec, without reading the whole stream.
pub fn probe_meta(
    reader: Box<dyn SeekRead>,
    ext: &str,
) -> Result<(TrackMeta, OutputSpec, Option<f64>)> {
    probe_meta_with_path(reader, ext, None)
}

/// Variant of [`probe_meta`] with the local file path (#54): ffprobe
/// then probes the file directly instead of the pipe.
pub fn probe_meta_with_path(
    reader: Box<dyn SeekRead>,
    ext: &str,
    local_path: Option<std::path::PathBuf>,
) -> Result<(TrackMeta, OutputSpec, Option<f64>)> {
    let ext_l = ext.to_ascii_lowercase();
    if ext_l == "dsf" || ext_l == "dff" {
        // #795: read the container's ID3v2 tags BEFORE building the decoder
        // (which seeks to data_offset). Best-effort: a corrupt ID3 must not
        // break the probe (default TrackMeta).
        let mut r = reader;
        let meta = crate::dsd::read_dsd_tags(&mut *r, &ext_l).unwrap_or_default();
        let d = DsdDecoder::new(r, meta)?;
        let meta = d.meta().clone();
        let spec = d.spec();
        let dur = d.duration_secs();
        let mut meta = meta;
        meta.format = Some(AudioFormat::Dsd {
            sample_rate: d.info().rate,
            channels: d.info().channels,
        });
        return Ok((meta, spec, dur));
    }
    let shared = shared_reader(reader, local_path);
    match PcmDecoder::new(Box::new(shared.clone()), &ext_l) {
        Ok(pcm) => {
            let meta = pcm.meta().clone();
            let spec = pcm.spec();
            let dur = pcm.duration_secs();
            Ok((meta, spec, dur))
        }
        Err(e) => crate::ffmpeg::ffmpeg_probe(shared).map_err(|fe| fallback_error(e, fe)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_credits_etendus_id3_et_vorbis() {
        let mut m = TrackMeta::default();
        apply_raw_tag(&mut m, "TCOM", "Max Richter");
        apply_raw_tag(&mut m, "TPE3", "Deutsche Grammophon");
        apply_raw_tag(&mut m, "PUBLISHER", "DG");
        apply_raw_tag(&mut m, "ISRC", "DEUM71800001");
        apply_raw_tag(&mut m, "TCOP", "© 2018");
        apply_raw_tag(&mut m, "COMPOSER", "Max Richter"); // vorbis: first wins
        apply_raw_tag(&mut m, "LABEL", "DG");
        // MusicBrainz (#26): vorbis + TXXX
        apply_raw_tag(&mut m, "MUSICBRAINZ_TRACKID", "rec-mbid-1");
        apply_raw_tag(&mut m, "MusicBrainz Recording Id", "ignore-premier-gagne");
        apply_raw_tag(&mut m, "MUSICBRAINZ_ARTISTID", "art-mbid-1");
        apply_raw_tag(&mut m, "MUSICBRAINZ_ALBUMID", "alb-mbid-1");
        apply_raw_tag(&mut m, "MUSICBRAINZ_RELEASEGROUPID", "rg-mbid-1");
        assert_eq!(m.mb_track_id.as_deref(), Some("rec-mbid-1"));
        assert_eq!(m.mb_artist_id.as_deref(), Some("art-mbid-1"));
        assert_eq!(m.mb_album_id.as_deref(), Some("alb-mbid-1"));
        assert_eq!(m.mb_release_group_id.as_deref(), Some("rg-mbid-1"));
        assert_eq!(m.composer.as_deref(), Some("Max Richter"));
        assert_eq!(m.producer.as_deref(), Some("Deutsche Grammophon"));
        assert_eq!(m.publisher.as_deref(), Some("DG"));
        assert_eq!(m.isrc.as_deref(), Some("DEUM71800001"));
        assert_eq!(m.copyright.as_deref(), Some("© 2018"));
        assert_eq!(m.label.as_deref(), Some("DG"));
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

    #[test]
    fn tags_credits_ne_ecrasent_pas_la_valeur_deja_lue() {
        let mut m = TrackMeta::default();
        apply_raw_tag(&mut m, "PRODUCER", "Premier");
        apply_raw_tag(&mut m, "TPE3", "Second");
        assert_eq!(m.producer.as_deref(), Some("Premier"));
    }
}
