//! ffprobe: tags, spec and duration of what symphonia does not know.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use auris_core::{AudioFormat, AurisError, Codec, Result};

use super::{Input, SharedReader, add_input, ffmpeg_path, ffprobe_path, input_kind};
use crate::decoder::{OutputSpec, TrackMeta};

/// Info extracted from `ffprobe -print_format json -show_format -show_streams`.
pub(super) struct ProbeInfo {
    pub(super) duration: Option<f64>,
    /// An HLS playlist without an end: a radio (#1145).
    endless: bool,
    pub(super) rate: u32,
    pub(super) channels: u8,
    pub(super) bits: u8,
    /// The `codec_name` of the audio stream, mapped to a known codec (#1209).
    codec: Option<Codec>,
    tags: HashMap<String, String>,
}

/// The `codec_name` ffprobe gives for the codecs Auris knows (#1209). Any
/// other name (pcm_s16le, truehd…) stays unknown, as before.
fn codec_from_name(name: &str) -> Option<Codec> {
    Some(match name {
        "opus" => Codec::Opus,
        "vorbis" => Codec::Ogg,
        "wmav1" | "wmav2" | "wmapro" | "wmalossless" => Codec::Wma,
        "aac" => Codec::Aac,
        "mp3" => Codec::Mp3,
        "flac" => Codec::Flac,
        "alac" => Codec::Alac,
        "ape" => Codec::Ape,
        "wavpack" => Codec::Wv,
        _ => return None,
    })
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

/// Longest probe of an address. ffprobe never gives up by itself on a radio
/// whose pieces are missing or do not answer (#1145); a real one takes 0.4 s. As
/// long as the silence after which the player says that a track is stuck.
const URL_PROBE_LIMIT: Duration = Duration::from_secs(15);

/// What `child` wrote on its output, killed after `limit`.
fn output_within(mut child: Child, limit: Duration) -> Result<Output> {
    let failed = |e: std::io::Error| AurisError::Decode(format!("ffprobe: {e}"));
    let mut pipe = child.stdout.take();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut stdout = Vec::new();
        let read = pipe.as_mut().map(|p| p.read_to_end(&mut stdout));
        let _ = tx.send(read.transpose().map(|_| stdout));
    });
    let Ok(stdout) = rx.recv_timeout(limit) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AurisError::Network(format!(
            "le flux ne donne aucun son depuis {} s",
            limit.as_secs()
        )));
    };
    Ok(Output {
        status: child.wait().map_err(failed)?,
        stdout: stdout.map_err(failed)?,
        stderr: Vec::new(),
    })
}

/// Probes a stream via ffprobe. If the source has a local path (#54), ffprobe
/// reads the file directly (`-i <path>`, seekable); otherwise the stream is
/// piped from `pipe:0` (the reader rewinds afterwards).
pub(super) fn run_ffprobe(src: SharedReader) -> Result<ProbeInfo> {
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
    let out = if matches!(input_kind(&src), Input::Url(_)) {
        output_within(child, URL_PROBE_LIMIT)?
    } else {
        child
            .wait_with_output()
            .map_err(|e| AurisError::Decode(format!("ffprobe: {e}")))?
    };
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
    parse_probe(&v)
}

fn parse_probe(v: &serde_json::Value) -> Result<ProbeInfo> {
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
    // a finished playlist has a duration
    let endless = duration.is_none()
        && format
            .get("format_name")
            .and_then(|n| n.as_str())
            .is_some_and(|n| n.split(',').any(|n| n == "hls"));
    let tags = format
        .get("tags")
        // Ogg (Opus) has its tags on the stream
        .or_else(|| stream0?.get("tags"))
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
    let codec = stream
        .get("codec_name")
        .and_then(|c| c.as_str())
        .and_then(codec_from_name);
    Ok(ProbeInfo {
        duration,
        endless,
        rate,
        channels,
        bits: bits_from_stream(stream),
        codec,
        tags,
    })
}

fn tag(tags: &HashMap<String, String>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| tags.get(*k).filter(|v| !v.is_empty()).cloned())
}

pub(super) fn meta_from_probe(info: &ProbeInfo) -> TrackMeta {
    let t = &info.tags;
    // "wm/year": the WMA attribute Windows writes, which ffprobe does not rename
    let year = crate::year::year_in(t, &["date", "year", "wm/year"]);
    let track_number = tag(t, &["track", "tracknumber"]).and_then(|v| {
        v.split('/')
            .next()
            .and_then(|n| n.trim().parse::<u32>().ok())
    });
    let mut replay_gain = None;
    for (key, value) in t {
        crate::replay_gain::read(&mut replay_gain, key, value);
    }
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
            codec: info.codec,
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
        replay_gain,
    }
}

/// Length of the stream, measured by a fast decode when its container does not
/// give it (OGG via pipe). A radio has none: that decode would never end (#245,
/// #1145). An HLS playlist has a size, so its reader looks like the one of a file.
pub(super) fn length(src: &SharedReader, info: &ProbeInfo) -> Result<Option<f64>> {
    if info.duration.is_some() || src.is_live() || info.endless {
        return Ok(info.duration);
    }
    let frames = count_decoded_frames(src.clone(), info.channels)?;
    Ok(Some(frames as f64 / info.rate.max(1) as f64))
}

/// Decodes the whole stream to f32le and returns the frame count.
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
    let duration = length(&src, &info)?;
    Ok((meta_from_probe(&info), spec, duration))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `format`: the container, which has no `tags` key if it has no tags.
    fn meta(format: serde_json::Value, stream: serde_json::Value) -> TrackMeta {
        let v = json!({
            "format": format,
            "streams": [
                { "codec_type": "video", "tags": { "title": "Cover" } },
                { "codec_type": "audio", "tags": stream },
            ],
        });
        meta_from_probe(&parse_probe(&v).unwrap())
    }

    #[test]
    fn opus_has_its_tags_on_the_stream_1090() {
        let tags = json!({ "title": "Gain", "R128_TRACK_GAIN": "-1280" });
        let m = meta(json!({ "format_name": "ogg" }), tags);
        assert_eq!(m.title.as_deref(), Some("Gain"));
        assert_eq!(m.replay_gain.unwrap().track_gain, Some(0.0));
    }

    #[test]
    fn the_tags_of_the_container_come_first() {
        let m = meta(
            json!({ "tags": { "title": "Song" } }),
            json!({ "title": "Stereo" }),
        );
        assert_eq!(m.title.as_deref(), Some("Song"));
        assert_eq!(m.replay_gain, None);
    }

    /// The `codec_name` of the audio stream, probed like the other tests of
    /// this file probe tags: a JSON text through `parse_probe`.
    fn probed(codec_name: Option<&str>) -> TrackMeta {
        let audio = match codec_name {
            Some(name) => json!({ "codec_type": "audio", "codec_name": name, "tags": {} }),
            None => json!({ "codec_type": "audio", "tags": {} }),
        };
        let v = json!({
            "format": {},
            "streams": [
                { "codec_type": "video", "tags": { "title": "Cover" } },
                audio,
            ],
        });
        meta_from_probe(&parse_probe(&v).unwrap())
    }

    /// #1209: an Opus file read « pcm · 48.0k · 32b · 2ch » because the probe
    /// dropped the codec of the stream. Each known `codec_name` maps to its
    /// `Codec`.
    #[test]
    fn the_stream_codec_names_the_format_1209() {
        let cases = [
            ("opus", Codec::Opus),
            ("vorbis", Codec::Ogg),
            ("wmav1", Codec::Wma),
            ("wmav2", Codec::Wma),
            ("wmapro", Codec::Wma),
            ("wmalossless", Codec::Wma),
            ("aac", Codec::Aac),
            ("mp3", Codec::Mp3),
            ("flac", Codec::Flac),
            ("alac", Codec::Alac),
            ("ape", Codec::Ape),
            ("wavpack", Codec::Wv),
        ];
        for (name, expected) in cases {
            let m = probed(Some(name));
            let Some(AudioFormat::Pcm {
                codec: Some(codec), ..
            }) = m.format
            else {
                panic!("{name}: no codec in {:?}", m.format);
            };
            assert_eq!(codec, expected, "{name}");
        }
    }

    /// Any other `codec_name` (pcm_s16le, truehd…) stays unknown, as does a
    /// stream without one: the format keeps `codec: None`.
    #[test]
    fn an_unknown_stream_codec_keeps_the_format_without_one_1209() {
        for name in ["pcm_s16le", "truehd", "mp2"] {
            let m = probed(Some(name));
            assert!(
                matches!(m.format, Some(AudioFormat::Pcm { codec: None, .. })),
                "{name}: {:?}",
                m.format
            );
        }
        let m = probed(None);
        assert!(matches!(
            m.format,
            Some(AudioFormat::Pcm { codec: None, .. })
        ));
    }

    #[test]
    fn a_playlist_without_an_end_is_a_radio_1145() {
        let endless = |format| {
            let streams = json!([{ "codec_type": "audio" }]);
            let v = json!({ "format": format, "streams": streams });
            parse_probe(&v).unwrap().endless
        };
        assert!(endless(json!({ "format_name": "hls" })));
        assert!(!endless(
            json!({ "format_name": "hls", "duration": "60.0" })
        ));
        assert!(!endless(json!({ "format_name": "ogg" })));
    }

    /// The server takes the request and never answers.
    #[test]
    fn a_probe_without_an_answer_is_given_up_1145() {
        let Some(ffprobe) = ffprobe_path() else {
            eprintln!("no ffprobe: skipped");
            return;
        };
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let child = Command::new(ffprobe)
            .arg(format!("http://{}/live.m3u8", silent.local_addr().unwrap()))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let start = std::time::Instant::now();
        assert!(output_within(child, Duration::from_millis(300)).is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
