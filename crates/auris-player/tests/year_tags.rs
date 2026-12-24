//! Year read from the date tag of real files (#1007).
//!
//! Fixtures generated with ffmpeg
//! (`-f lavfi -i sine=frequency=440:duration=0.1 -ar 8000 -ac 1`):
//! `... -c:a flac -metadata DATE=24-05-2019 date.flac`
//! `... -c:a aac -metadata date=2019-05-24T07:00:00Z date.m4a` (`©day` atom)
//! `... -c:a wmav2 -metadata WM/Year=2019 date.wma` (name Windows writes)
use auris_player::ffmpeg::{ffmpeg_path, ffprobe_path};
use auris_player::{TrackMeta, open_decoder, probe_meta};
use auris_sources::SeekRead;
use std::fs::File;
use std::path::PathBuf;

fn fixture(name: &str) -> Box<dyn SeekRead> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    Box::new(File::open(path).unwrap())
}

/// Year seen by a scan (`probe_meta`) and by playback (`open_decoder`).
fn years(name: &str) -> (Option<u32>, Option<u32>) {
    let ext = name.rsplit('.').next().unwrap();
    let (probed, ..) = probe_meta(fixture(name), ext).unwrap();
    let opened = open_decoder(fixture(name), ext, TrackMeta::default()).unwrap();
    (probed.year, opened.meta().year)
}

#[test]
fn flac_date_starting_with_the_day_1007() {
    assert_eq!(years("date.flac"), (Some(2019), Some(2019)));
}

#[test]
fn m4a_day_atom_1007() {
    assert_eq!(years("date.m4a"), (Some(2019), Some(2019)));
}

#[test]
fn wma_year_attribute_1007() {
    // symphonia has no WMA: skipped without the ffmpeg fallback (CI)
    if ffmpeg_path().is_none() || ffprobe_path().is_none() {
        return;
    }
    assert_eq!(years("date.wma"), (Some(2019), Some(2019)));
}
