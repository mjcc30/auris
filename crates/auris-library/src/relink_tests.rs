use auris_core::Codec;

use super::*;

/// A 16/44.1 file with tags, by address, length and size.
fn track(uri: &str, seconds: f64, bytes: u64) -> Track {
    let mut t = Track::new(
        format!("src://{uri}"),
        uri.split('/').next().unwrap().into(),
    );
    t.title = "Song".into();
    t.artist = "Artist".into();
    t.album = "Album".into();
    t.duration_secs = Some(seconds);
    t.size_bytes = Some(bytes);
    t.format = Some(AudioFormat::Pcm {
        sample_rate: 44_100,
        bits: 16,
        channels: 2,
        codec: None,
    });
    t
}

/// Address found for `t` among `candidates`, in any order.
fn found(t: &Track, candidates: &[Track]) -> Option<String> {
    let mut list: Vec<&Track> = candidates.iter().collect();
    let first = same_music(t, &list).map(|t| t.uri.clone());
    list.reverse();
    assert_eq!(same_music(t, &list).map(|t| t.uri.clone()), first);
    first
}

#[test]
fn the_same_file_elsewhere_is_found_1165() {
    let old = track("s/a/1.flac", 100.0, 5000);
    let moved = track("new/b/other name.flac", 100.4, 5000);
    let other = track("new/b/2.flac", 100.0, 6000);
    assert_eq!(found(&old, &[other, moved.clone()]), Some(moved.uri));
    assert_eq!(found(&old, &[]), None);
}

#[test]
fn of_several_copies_the_nearest_address_wins_1165() {
    let old = track("s/live/cd1/1.flac", 100.0, 5000);
    let [a, b, c] =
        ["n/best/1.flac", "n/x/cd1/1.flac", "n/y/cd1/1.flac"].map(|uri| track(uri, 100.0, 5000));
    let all = [a.clone(), c, b.clone()];
    assert_eq!(found(&old, &all), Some(b.uri));
    assert_eq!(found(&track("s/2.flac", 100.0, 5000), &all), Some(a.uri));
}

#[test]
fn a_file_with_another_size_is_found_when_it_is_alone_1165() {
    let old = track("s/1.flac", 100.0, 5000);
    let tagged = track("n/1.FLAC", 100.0, 5100);
    assert_eq!(
        found(&old, std::slice::from_ref(&tagged)),
        Some(tagged.uri.clone())
    );
    // two of them: nothing tells which one
    let again = track("n/2.flac", 101.0, 5200);
    assert_eq!(found(&old, &[tagged.clone(), again]), None);
    // the codec was not known by an older Auris
    let mut known = tagged;
    known.format = Some(AudioFormat::Pcm {
        sample_rate: 44_100,
        bits: 16,
        channels: 2,
        codec: Some(Codec::Flac),
    });
    assert!(found(&old, &[known]).is_some());
}

#[test]
fn another_version_is_not_the_same_music_1165() {
    let old = track("s/1.flac", 100.0, 5000);
    let longer = track("n/1.flac", 103.0, 5000);
    let mp3 = track("n/1.mp3", 100.0, 900);
    let mut hi_res = track("n/1.flac", 100.0, 9000);
    hi_res.format = Some(AudioFormat::Pcm {
        sample_rate: 44_100,
        bits: 24,
        channels: 2,
        codec: None,
    });
    let mut unknown = track("n/1.flac", 100.0, 5001);
    unknown.format = None;
    let mut no_length = track("n/1.flac", 100.0, 5000);
    no_length.duration_secs = None;
    for other in [longer, mp3, hi_res, unknown, no_length] {
        assert_eq!(found(&old, std::slice::from_ref(&other)), None, "{other:?}");
    }
    // beside the right one, they do not count
    let same = track("n/2.flac", 100.0, 5050);
    let mp3 = track("n/2.mp3", 100.0, 900);
    assert_eq!(found(&old, &[mp3, same.clone()]), Some(same.uri));
}

#[test]
fn a_dsd_file_is_found_by_its_rate_1165() {
    let dsd = |uri: &str, sample_rate, bytes| Track {
        format: Some(AudioFormat::Dsd {
            sample_rate,
            channels: 2,
        }),
        ..track(uri, 100.0, bytes)
    };
    let old = dsd("s/1.dsf", 2_822_400, 10);
    assert!(found(&old, &[dsd("n/1.dsf", 2_822_400, 11)]).is_some());
    assert!(found(&old, &[dsd("n/1.dsf", 5_644_800, 11)]).is_none());
}

#[test]
fn a_file_without_tags_needs_its_exact_size_1165() {
    let untagged = |uri: &str, bytes| {
        let none = Track::new(String::new(), String::new());
        Track {
            artist: none.artist,
            album: none.album,
            ..track(uri, 100.0, bytes)
        }
    };
    let old = untagged("s/1.flac", 5000);
    assert_eq!(found(&old, &[untagged("n/1.flac", 5001)]), None);
    assert!(found(&old, &[untagged("n/1.flac", 5000)]).is_some());
}

#[test]
fn an_online_track_is_no_file_1165() {
    use auris_core::{Source, SourceKind};
    let source = |id: &str, kind| Source {
        id: id.into(),
        name: id.into(),
        kind,
        enabled: true,
    };
    let sources = SourcesManager::new(vec![
        source("web", SourceKind::Archive),
        source("dlna", SourceKind::Upnp { url: "x".into() }),
    ])
    .unwrap();
    let is = |uri: &str| is_file(&sources, &track(uri, 1.0, 1));
    assert!(!is("web/file/x/1.flac"));
    assert!(is("dlna/no extension"));
    assert!(is("unknown/1.flac"));
    assert!(!is("deezer/track/42"));
    let web = Track::new("https://x.org/1.mp3".into(), "http".into());
    assert!(!is_file(&sources, &web));
}
