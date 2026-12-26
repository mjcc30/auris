//! ALAC tracks indexed before #1089 were stored as 16 bits, 0 in a CAF: a start
//! reads their files again, without a scan.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{AudioFormat, Codec, Source, Track};
use auris_library::{DATA_DIRS, Library};
use auris_sources::{SourcesManager, make_uri};

fn pcm(bits: u8, codec: Option<Codec>) -> AudioFormat {
    AudioFormat::Pcm {
        sample_rate: 96_000,
        bits,
        channels: 1,
        codec,
    }
}

fn track(source: &str, file: &str, format: AudioFormat) -> Track {
    let mut t = Track::new(make_uri(source, file), source.into());
    t.id = file.into();
    t.title = format!("title of {file}");
    t.added_at = 1_000;
    t.format = Some(format);
    t.finalize_keys();
    t
}

/// The index as an older Auris left it.
fn write_index(data: &Path, tracks: &[Track]) {
    let db = sled::open(data.join(DATA_DIRS[0])).unwrap();
    let (stored, by_uri) = (db.open_tree("tracks"), db.open_tree("by_uri"));
    let (stored, by_uri) = (stored.unwrap(), by_uri.unwrap());
    for t in tracks {
        stored
            .insert(t.id.as_bytes(), serde_json::to_vec(t).unwrap())
            .unwrap();
        by_uri
            .insert(t.uri.as_bytes(), serde_json::to_vec(&t.id).unwrap())
            .unwrap();
    }
    db.flush().unwrap();
}

#[test]
fn a_start_reads_the_depth_of_alac_tracks_again_1089() {
    let data = std::env::temp_dir().join(format!("auris-1089-{}", uuid::Uuid::new_v4()));
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../auris-player/tests/fixtures");
    let source = Source::new_local("music", fixtures.to_str().unwrap());
    let id = source.id.clone();
    write_index(
        &data,
        &[
            // indexed before #727: the codec was not stored
            track(&id, "alac24.m4a", pcm(16, None)),
            track(&id, "alac24.caf", pcm(0, Some(Codec::Alac))),
            track(&id, "alac16.m4a", pcm(16, Some(Codec::Alac))),
        ],
    );

    let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());
    let lib = Library::open(&data, sources).unwrap();
    let bits = |file: &str| match lib.track(file).unwrap().format {
        Some(AudioFormat::Pcm { bits, .. }) => bits,
        other => panic!("{file}: {other:?}"),
    };
    let start = Instant::now();
    while (bits("alac24.m4a"), bits("alac24.caf")) != (24, 24) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "still {} and {} bits",
            bits("alac24.m4a"),
            bits("alac24.caf")
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(bits("alac16.m4a"), 16);
    // nothing but the format changes
    let t = lib.track("alac24.m4a").unwrap();
    assert_eq!(
        (t.title.as_str(), t.added_at),
        ("title of alac24.m4a", 1_000)
    );
    assert_eq!(t.format, Some(pcm(24, Some(Codec::Alac))));
    drop(lib);
    let _ = std::fs::remove_dir_all(&data);
}
