//! ffmpeg fallback: decode via an external `ffmpeg` process the formats that
//! symphonia 0.6 doesn't know (Opus, WMA, APE, TTA, Musepack...).
//!
//! The file content is piped from the `SeekRead` (src:// local/SMB/HTTP/UPnP),
//! so no assumption about the source protocol. `ffprobe` provides duration,
//! spec and tags; `ffmpeg -f f32le` provides the PCM. A seek restarts the process
//! with `-ss <secs>` (the engine resets its playback position to zero).
//!
//! Binary detection: env `AURIS_FFMPEG` / `AURIS_FFPROBE`, else PATH.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use auris_core::{AudioFormat, AurisError, MutexExt, Result};
use auris_sources::SeekRead;

use crate::decoder::{ChunkData, Decoder, OutputSpec, TrackMeta};

/// Reader shared between the symphonia attempt and the ffmpeg fallback:
/// the same seekable stream serves both (we rewind to the start before the fallback).
#[derive(Clone)]
pub struct SharedReader {
    inner: Arc<Mutex<Box<dyn SeekRead>>>,
    local_path: Option<PathBuf>,
    source_url: Option<String>,
    is_live: bool,
}

impl SharedReader {
    pub fn new(r: Box<dyn SeekRead>) -> Self {
        SharedReader {
            inner: Arc::new(Mutex::new(r)),
            local_path: None,
            source_url: None,
            is_live: false,
        }
    }
    /// Attaches the local file path (local/USB source): the ffmpeg fallback
    /// then reads the file directly (`-i <path>`) instead of the pipe, which
    /// makes ffprobe and the seek native and instant (#54).
    pub fn with_local_path(r: Box<dyn SeekRead>, path: PathBuf) -> Self {
        SharedReader {
            inner: Arc::new(Mutex::new(r)),
            local_path: Some(path),
            source_url: None,
            is_live: false,
        }
    }
    /// Attaches the origin HTTP(S) URL of the stream (HLS radio #245): the
    /// ffmpeg fallback then probes/decodes the URL directly, not the pipe.
    pub fn with_url(mut self, url: String) -> Self {
        self.source_url = Some(url);
        self
    }
    /// Marks the stream as live (never-ending, e.g. radio): the duration is
    /// then left unknown instead of being measured by a full decode (#245).
    pub fn mark_live(mut self) -> Self {
        self.is_live = true;
        self
    }
    /// Local path of the underlying file, if known.
    pub fn local_path(&self) -> Option<&Path> {
        self.local_path.as_deref()
    }
    /// Origin HTTP(S) URL of the stream, when known (radio/HLS #245).
    pub fn source_url(&self) -> Option<&str> {
        self.source_url.as_deref()
    }
    /// True for a never-ending stream (live radio #245).
    pub fn is_live(&self) -> bool {
        self.is_live
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Box<dyn SeekRead>> {
        self.inner.lock_or_recover()
    }
    pub fn rewind(&self) -> Result<()> {
        self.lock()
            .seek(SeekFrom::Start(0))
            .map_err(|e| AurisError::Decode(format!("rewind: {e}")))?;
        Ok(())
    }
}

impl Read for SharedReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.lock().read(buf)
    }
}
impl Seek for SharedReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.lock().seek(pos)
    }
}

/// Path of `ffmpeg`: env AURIS_FFMPEG, else lookup in the PATH.
pub fn ffmpeg_path() -> Option<PathBuf> {
    ffmpeg_path_opt()
}

fn ffmpeg_path_opt() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("AURIS_FFMPEG")
        && !p.is_empty()
    {
        return Some(PathBuf::from(p));
    }
    find_in_path("ffmpeg")
}

/// True if a usable ffmpeg binary is available.
pub fn ffmpeg_disponible() -> bool {
    ffmpeg_path().map(|p| p.is_file()).unwrap_or(false)
}

/// Path of `ffprobe`: env AURIS_FFPROBE, else next to ffmpeg, else PATH.
pub fn ffprobe_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("AURIS_FFPROBE")
        && !p.is_empty()
    {
        return Some(PathBuf::from(p));
    }
    if let Some(f) = ffmpeg_path() {
        let name = if cfg!(windows) {
            "ffprobe.exe"
        } else {
            "ffprobe"
        };
        let sibling = f.with_file_name(name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    find_in_path("ffprobe")
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(&exe))
        .find(|p| p.is_file())
}

/// Browser-like User-Agent sent when ffprobe/ffmpeg fetch a stream URL
/// directly (#245: some CDNs reject the default ffmpeg UA).
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// How ffprobe/ffmpeg read the stream: local file, direct HTTP(S) URL (HLS
/// radio #245 — an m3u8 read from `pipe:0` cannot resolve its relative
/// segment URLs), or the piped stream.
enum Input {
    File(PathBuf),
    Url(String),
    Pipe,
}

fn input_kind(src: &SharedReader) -> Input {
    if let Some(p) = src.local_path() {
        return Input::File(p.to_path_buf());
    }
    if let Some(u) = src.source_url()
        && (u.starts_with("http://") || u.starts_with("https://"))
    {
        return Input::Url(u.to_string());
    }
    Input::Pipe
}

/// Adds the input (`-i ...`) to `cmd`, with `-ss` when `ss` is set. Returns
/// true when the input is a pipe (the caller must then feed its stdin).
fn add_input(cmd: &mut Command, src: &SharedReader, ss: Option<f64>) -> bool {
    match input_kind(src) {
        Input::File(p) => {
            if let Some(ss) = ss.filter(|s| *s > 0.0) {
                cmd.arg("-ss").arg(format!("{ss:.3}"));
            }
            cmd.arg("-i").arg(p);
            false
        }
        Input::Url(u) => {
            // Input options: HLS playlists may use non-standard segment
            // extensions, and some CDNs require a browser UA / the stream
            // URL as Referer (#245).
            cmd.args([
                "-allowed_extensions",
                "ALL",
                "-user_agent",
                BROWSER_UA,
                "-referer",
                &u,
            ]);
            if let Some(ss) = ss.filter(|s| *s > 0.0) {
                // input seek: a URL is seekable, unlike a pipe
                cmd.arg("-ss").arg(format!("{ss:.3}"));
            }
            cmd.arg("-i").arg(&u);
            false
        }
        Input::Pipe => {
            cmd.arg("-i").arg("pipe:0");
            cmd.stdin(Stdio::piped());
            if let Some(ss) = ss.filter(|s| *s > 0.0) {
                // output seek: a pipe is not seekable, an input `-ss` would
                // produce no bytes
                cmd.arg("-ss").arg(format!("{ss:.3}"));
            }
            true
        }
    }
}

/// Info extracted from `ffprobe -print_format json -show_format -show_streams`.
struct ProbeInfo {
    duration: Option<f64>,
    rate: u32,
    channels: u8,
    bits: u8,
    tags: HashMap<String, String>,
}

fn bits_from_stream(st: &serde_json::Value) -> u8 {
    if let Some(b) = st.get("bits_per_raw_sample").and_then(|v| v.as_u64())
        && b > 0
        && b <= 64
    {
        return b as u8;
    }
    match st.get("sample_fmt").and_then(|v| v.as_str()).unwrap_or("") {
        "u8" | "u8p" => 8,
        "s16" | "s16p" => 16,
        "s64" | "s64p" => 64,
        _ => 32, // s32/flt and compressed codecs (opus -> f32)
    }
}

/// Probes a stream via ffprobe. If the source has a local path (#54), ffprobe
/// reads the file directly (`-i <path>`, seekable); otherwise the stream is
/// piped from `pipe:0` (the reader rewinds afterwards).
fn run_ffprobe(src: SharedReader) -> Result<ProbeInfo> {
    let ffprobe = ffprobe_path().ok_or_else(|| {
        AurisError::UnsupportedFormat(
            "ffprobe introuvable (definir AURIS_FFPROBE ou installer ffmpeg)".into(),
        )
    })?;
    // A direct URL input needs no rewind of the reader (live stream #245).
    if !matches!(input_kind(&src), Input::Url(_)) {
        src.rewind()?;
    }
    let mut cmd = Command::new(ffprobe);
    cmd.args([
        "-v",
        "error",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ]);
    let piped = add_input(&mut cmd, &src, None);
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| AurisError::Decode(format!("spawn ffprobe: {e}")))?;
    let feeder = if piped {
        let mut stdin = child.stdin.take().unwrap();
        let mut src2 = src.clone();
        Some(std::thread::spawn(move || {
            let mut buf = [0u8; 65536];
            loop {
                match src2.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if stdin.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        }))
    } else {
        None
    };
    let out = child
        .wait_with_output()
        .map_err(|e| AurisError::Decode(format!("ffprobe: {e}")))?;
    if let Some(f) = feeder {
        let _ = f.join();
    }
    if !matches!(input_kind(&src), Input::Url(_)) {
        src.rewind()?;
    }
    if !out.status.success() {
        return Err(AurisError::UnsupportedFormat(
            "ffprobe a echoue sur ce flux".into(),
        ));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| AurisError::Decode(format!("ffprobe json: {e}")))?;
    let format = &v["format"];
    let mut duration = format
        .get("duration")
        .and_then(|d| d.as_str())
        .and_then(|d| d.parse::<f64>().ok());
    let stream0 = v["streams"].as_array().and_then(|s| {
        s.iter()
            .find(|st| st.get("codec_type").and_then(|c| c.as_str()) == Some("audio"))
    });
    if duration.is_none() {
        // some containers (OGG/Opus via pipe) have no global duration
        if let Some(st) = stream0 {
            duration = st
                .get("duration")
                .and_then(|d| d.as_str())
                .and_then(|d| d.parse::<f64>().ok());
        }
    }
    let tags = format
        .get("tags")
        .and_then(|t| t.as_object())
        .map(|o| {
            o.iter()
                .map(|(k, v)| (k.to_lowercase(), v.as_str().unwrap_or("").to_string()))
                .collect()
        })
        .unwrap_or_default();
    let stream = stream0
        .ok_or_else(|| AurisError::UnsupportedFormat("ffprobe: pas de flux audio".into()))?;
    let rate = stream
        .get("sample_rate")
        .and_then(|r| r.as_str())
        .and_then(|r| r.parse::<u32>().ok())
        .unwrap_or(44100);
    let channels = stream
        .get("channels")
        .and_then(|c| c.as_u64())
        .unwrap_or(2)
        .min(255) as u8;
    Ok(ProbeInfo {
        duration,
        rate,
        channels,
        bits: bits_from_stream(stream),
        tags,
    })
}

fn tag(tags: &HashMap<String, String>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| tags.get(*k).filter(|v| !v.is_empty()).cloned())
}

fn meta_from_probe(info: &ProbeInfo) -> TrackMeta {
    let t = &info.tags;
    // "wm/year": the WMA attribute Windows writes, which ffprobe does not rename
    let year = crate::year::year_in(t, &["date", "year", "wm/year"]);
    let track_number = tag(t, &["track", "tracknumber"]).and_then(|v| {
        v.split('/')
            .next()
            .and_then(|n| n.trim().parse::<u32>().ok())
    });
    TrackMeta {
        title: tag(t, &["title"]),
        artist: tag(t, &["artist"]),
        album: tag(t, &["album"]),
        album_artist: tag(t, &["album_artist", "albumartist"]),
        track_number,
        disc_number: tag(t, &["disc", "discnumber"]).and_then(|v| {
            v.split('/')
                .next()
                .and_then(|n| n.trim().parse::<u32>().ok())
        }),
        year,
        genre: tag(t, &["genre"]),
        duration_secs: info.duration,
        format: Some(AudioFormat::Pcm {
            sample_rate: info.rate,
            bits: info.bits,
            channels: info.channels,
            codec: None,
        }),
        has_cover: false,
        cover: None,
        lyrics: tag(t, &["lyrics", "lyrics-xxx", "unsyncedlyrics"]),
        comment: tag(t, &["comment"]),
        composer: tag(t, &["composer"]),
        producer: tag(t, &["producer"]),
        label: tag(t, &["label", "recordlabel"]),
        publisher: tag(t, &["publisher"]),
        isrc: tag(t, &["isrc"]),
        copyright: tag(t, &["copyright"]),
        // MusicBrainz (#26): vorbis MUSICBRAINZ_* or ID3 TXXX (keys in lowercase
        // after ffprobe, e.g. `musicbrainz recording id`).
        mb_track_id: tag(t, &["musicbrainz_trackid", "musicbrainz recording id"]),
        mb_artist_id: tag(t, &["musicbrainz_artistid", "musicbrainz artist id"]),
        mb_album_id: tag(t, &["musicbrainz_albumid", "musicbrainz album id"]),
        mb_release_group_id: tag(
            t,
            &["musicbrainz_releasegroupid", "musicbrainz release group id"],
        ),
    }
}

/// Decodes the whole stream to f32le and returns the frame count (for the duration
/// when ffprobe doesn't know it, e.g. OGG via pipe).
fn count_decoded_frames(src: SharedReader, channels: u8) -> Result<u64> {
    let ffmpeg = ffmpeg_path().ok_or_else(|| {
        AurisError::UnsupportedFormat("ffmpeg introuvable (AURIS_FFMPEG ou PATH)".into())
    })?;
    if !matches!(input_kind(&src), Input::Url(_)) {
        src.rewind()?;
    }
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error"]);
    let piped = add_input(&mut cmd, &src, None);
    cmd.args(["-vn", "-f", "f32le", "-acodec", "pcm_f32le", "pipe:1"]);
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| AurisError::Decode(format!("spawn ffmpeg: {e}")))?;
    let feeder = if piped {
        let mut stdin = child.stdin.take().unwrap();
        let mut src2 = src.clone();
        Some(std::thread::spawn(move || {
            let mut buf = [0u8; 65536];
            loop {
                match src2.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if stdin.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        }))
    } else {
        None
    };
    let mut stdout = child.stdout.take().unwrap();
    let mut total = 0u64;
    let mut buf = [0u8; 65536];
    loop {
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => total += n as u64,
            Err(_) => break,
        }
    }
    let _ = child.wait();
    if let Some(f) = feeder {
        let _ = f.join();
    }
    if !matches!(input_kind(&src), Input::Url(_)) {
        src.rewind()?;
    }
    Ok(total / 4 / channels.max(1) as u64)
}

/// Probes (metadata + spec + duration) a stream via ffprobe, with measurement of
/// duration by fast decode if the container doesn't carry it.
pub fn ffmpeg_probe(src: SharedReader) -> Result<(TrackMeta, OutputSpec, Option<f64>)> {
    let info = run_ffprobe(src.clone())?;
    let spec = OutputSpec {
        rate: info.rate,
        channels: info.channels,
        bits: info.bits,
        is_dsd_dop: false,
    };
    let duration = match info.duration {
        Some(d) => Some(d),
        // Live URL (#245): decoding to measure the duration would never end.
        None if src.is_live() => None,
        None => {
            let frames = count_decoded_frames(src, info.channels)?;
            Some(frames as f64 / info.rate.max(1) as f64)
        }
    };
    Ok((meta_from_probe(&info), spec, duration))
}

/// PCM decoder based on an ffmpeg process (`-f f32le` output).
pub struct FfmpegDecoder {
    src: SharedReader,
    spec: OutputSpec,
    duration: Option<f64>,
    meta: TrackMeta,
    child: Option<Child>,
    feeder: Option<JoinHandle<()>>,
    buf: Vec<u8>,
    pos: usize,
    eof: bool,
    frames: u64,
}

impl FfmpegDecoder {
    pub fn new(src: SharedReader) -> Result<Self> {
        if !ffmpeg_disponible() {
            return Err(AurisError::UnsupportedFormat(
                "ffmpeg introuvable (definir AURIS_FFMPEG ou installer ffmpeg)".into(),
            ));
        }
        let info = run_ffprobe(src.clone())?;
        let spec = OutputSpec {
            rate: info.rate,
            channels: info.channels,
            bits: info.bits,
            is_dsd_dop: false,
        };
        // Missing duration (e.g. OGG via pipe): measured by fast decode.
        // Not on a live URL (#245): the decode would never end.
        let duration = match info.duration {
            Some(d) => Some(d),
            None if src.is_live() => None,
            None => count_decoded_frames(src.clone(), info.channels)
                .ok()
                .map(|f| f as f64 / info.rate.max(1) as f64),
        };
        let mut d = FfmpegDecoder {
            src,
            spec,
            duration,
            meta: meta_from_probe(&info),
            child: None,
            feeder: None,
            buf: Vec::new(),
            pos: 0,
            eof: false,
            frames: 0,
        };
        d.spawn(0.0)?;
        Ok(d)
    }

    /// (Re)starts ffmpeg from `ss` seconds.
    fn spawn(&mut self, ss: f64) -> Result<()> {
        self.kill_child();
        if !matches!(input_kind(&self.src), Input::Url(_)) {
            self.src.rewind()?;
        }
        self.buf.clear();
        self.pos = 0;
        self.eof = false;
        let ffmpeg = ffmpeg_path().unwrap();
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error"]);
        // Local file: `-ss` before `-i` = native container seek, near-instant
        // even on a big file (#54). Direct URL (#245): no feeder, no rewind.
        let piped = add_input(&mut cmd, &self.src, Some(ss));
        cmd.args([
            "-vn",
            "-sn",
            "-dn",
            "-f",
            "f32le",
            "-acodec",
            "pcm_f32le",
            "pipe:1",
        ]);
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| AurisError::Decode(format!("spawn ffmpeg: {e}")))?;
        let feeder = if piped {
            let mut stdin = child.stdin.take().unwrap();
            let mut src = self.src.clone();
            Some(std::thread::spawn(move || {
                let mut buf = [0u8; 65536];
                loop {
                    match src.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if stdin.write_all(&buf[..n]).is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            }))
        } else {
            None
        };
        self.child = Some(child);
        self.feeder = feeder;
        Ok(())
    }

    fn kill_child(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(t) = self.feeder.take() {
            let _ = t.join();
        }
    }

    fn fill(&mut self) -> Result<()> {
        if self.eof {
            return Ok(());
        }
        let mut tmp = [0u8; 65536];
        let n = self
            .child
            .as_mut()
            .and_then(|c| c.stdout.as_mut())
            .ok_or_else(|| AurisError::Decode("ffmpeg sans stdout".into()))?
            .read(&mut tmp)
            .map_err(|e| AurisError::Decode(format!("read ffmpeg: {e}")))?;
        if n == 0 {
            self.eof = true;
        } else {
            self.buf.extend_from_slice(&tmp[..n]);
        }
        Ok(())
    }
}

impl Decoder for FfmpegDecoder {
    fn spec(&self) -> OutputSpec {
        self.spec
    }
    fn duration_secs(&self) -> Option<f64> {
        self.duration.or_else(|| {
            if self.eof && self.frames > 0 {
                Some(self.frames as f64 / self.spec.rate.max(1) as f64)
            } else {
                None
            }
        })
    }
    fn meta(&self) -> &TrackMeta {
        &self.meta
    }
    fn next_chunk(&mut self, max_frames: usize) -> Result<Option<ChunkData>> {
        let channels = self.spec.channels.max(1) as usize;
        let need = max_frames.saturating_mul(channels).saturating_mul(4);
        while self.buf.len() - self.pos < need && !self.eof {
            self.fill()?;
        }
        let avail = self.buf.len() - self.pos;
        let take = avail.min(need) & !3;
        if take == 0 {
            return Ok(None);
        }
        let mut out = Vec::with_capacity(take / 4);
        for c in self.buf[self.pos..self.pos + take].as_chunks::<4>().0 {
            out.push(f32::from_le_bytes(*c));
        }
        self.pos += take;
        if self.pos >= self.buf.len() {
            self.buf.clear();
            self.pos = 0;
        }
        self.frames += (take / 4 / channels) as u64;
        Ok(Some(ChunkData::F32(out)))
    }
    fn seek(&mut self, secs: f64) -> Result<()> {
        self.spawn(secs)
    }
}

impl Drop for FfmpegDecoder {
    fn drop(&mut self) {
        self.kill_child();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_kind_url_vs_pipe() {
        let r = SharedReader::new(Box::new(std::io::Cursor::new(Vec::<u8>::new())));
        assert!(matches!(input_kind(&r), Input::Pipe));
        // HLS radio URL (#245): ffprobe/ffmpeg read the URL directly
        let r = r.with_url("https://live.example.com/radio/index.m3u8".to_string());
        match input_kind(&r) {
            Input::Url(u) => assert!(u.contains("index.m3u8"), "{u}"),
            _ => panic!("expected Url input"),
        }
        // Non-HTTP source URL: stays on the pipe
        let r = r.with_url("not-a-url".to_string());
        assert!(matches!(input_kind(&r), Input::Pipe));
    }
}
