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

/// #1209 review: on a 24-bit WavPack (and APE, same path) ffprobe writes
/// `bits_per_raw_sample` as a string ("24"), which `bits_from_stream` read as
/// a number only: the file was announced as 32 bits. The stored depth is read
/// as a string too and shows in the format; `info.bits`, which chooses the
/// output format, does not change.
#[test]
fn a_string_bits_per_raw_sample_gives_the_stored_depth_1209() {
    let audio = json!({
        "codec_type": "audio",
        "codec_name": "wavpack",
        "sample_fmt": "s32p",
        "bits_per_raw_sample": "24",
        "sample_rate": "96000",
        "channels": 2,
        "tags": {},
    });
    let v = json!({ "format": {}, "streams": [audio] });
    let info = parse_probe(&v).unwrap();
    assert_eq!(info.bits, 32, "the output format keeps the sample depth");
    let m = meta_from_probe(&info);
    let Some(AudioFormat::Pcm {
        bits,
        codec: Some(Codec::Wv),
        ..
    }) = m.format
    else {
        panic!("no Wv format in {:?}", m.format);
    };
    assert_eq!(bits, 24, "the stored depth comes from the string");
}

/// A `bits_per_raw_sample` outside 1..=64, as a string or a number, is
/// ignored; a number in range fed `bits_from_stream` already and still does.
#[test]
fn an_out_of_range_bits_per_raw_sample_is_ignored_1209() {
    let depth = |value: serde_json::Value| {
        let audio = json!({
            "codec_type": "audio",
            "sample_fmt": "s32p",
            "bits_per_raw_sample": value,
            "tags": {},
        });
        let v = json!({ "format": {}, "streams": [audio] });
        let info = parse_probe(&v).unwrap();
        let m = meta_from_probe(&info);
        let Some(AudioFormat::Pcm { bits, .. }) = m.format else {
            panic!("no Pcm format in {:?}", m.format);
        };
        (info.bits, bits)
    };
    assert_eq!(depth(json!("0")), (32, 32));
    assert_eq!(depth(json!("100")), (32, 32));
    assert_eq!(depth(json!(100)), (32, 32));
    assert_eq!(depth(json!(24)), (24, 24));
    assert_eq!(depth(json!("24")), (32, 24));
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
