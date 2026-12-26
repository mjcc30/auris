//! ffprobe: tags, spec and duration of what symphonia does not know.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Command, Stdio};

use auris_core::{AudioFormat, AurisError, Result};

use super::{Input, SharedReader, add_input, ffmpeg_path, ffprobe_path, input_kind};
use crate::decoder::{OutputSpec, TrackMeta};

/// Info extracted from `ffprobe -print_format json -show_format -show_streams`.
pub(super) struct ProbeInfo {
    pub(super) duration: Option<f64>,
    pub(super) rate: u32,
    pub(super) channels: u8,
    pub(super) bits: u8,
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
        replay_gain,
    }
}

/// Decodes the whole stream to f32le and returns the frame count (for the duration
/// when ffprobe doesn't know it, e.g. OGG via pipe).
pub(super) fn count_decoded_frames(src: SharedReader, channels: u8) -> Result<u64> {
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
}
