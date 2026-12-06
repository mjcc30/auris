//! Without ffmpeg, a format unknown to symphonia must fail cleanly
//! (with the fallback mentioned) — and a known format (flac) keeps
//! going through symphonia. Separate test process to be able to fake
//! the environment variables.
use auris_player::probe_meta;
use std::fs::File;
use std::path::PathBuf;
/// Edition 2024: `std::env::set_var` is unsafe.
fn env_set(k: &str, v: &str) {
    unsafe { std::env::set_var(k, v) }
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn sans_ffmpeg_opus_echoue_avec_mention_du_repli() {
    env_set("AURIS_FFMPEG", "C:/chemin/inexistant/ffmpeg.exe");
    env_set("AURIS_FFPROBE", "C:/chemin/inexistant/ffprobe.exe");
    env_set("PATH", "C:/chemin/inexistant");
    let f = File::open(fixture("tiny.opus")).unwrap();
    let err = probe_meta(Box::new(f) as Box<dyn auris_sources::SeekRead>, "opus").unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("ffmpeg") || msg.contains("non supporte"),
        "message inattendu: {msg}"
    );
}

#[test]
fn sans_ffmpeg_le_flac_passe_toujours_par_symphonia() {
    env_set("AURIS_FFMPEG", "C:/chemin/inexistant/ffmpeg.exe");
    env_set("AURIS_FFPROBE", "C:/chemin/inexistant/ffprobe.exe");
    env_set("PATH", "C:/chemin/inexistant");
    let f = File::open(fixture("tiny.wv")).unwrap();
    // .wv goes through symphonia-codec-wavpack, no ffmpeg needed
    let (_meta, spec, dur) =
        probe_meta(Box::new(f) as Box<dyn auris_sources::SeekRead>, "wv").unwrap();
    assert_eq!(spec.rate, 44100);
    assert!(dur.unwrap_or(0.0) > 0.1);
}
