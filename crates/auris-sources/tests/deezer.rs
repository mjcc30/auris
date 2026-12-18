//! Tests for the Deezer browse tree (#315): root -> charts (tracks/albums/
//! artists) + editorial playlists -> album/artist/playlist leaves.
//! Pure routing/parsing only; no network.

use auris_core::BrowseEntry;
use auris_sources::deezer::{
    DeezerPath, album_dir, artist_dir, dir_entry, parse_rel, playlist_dir, root_dirs,
};
use serde_json::json;

#[test]
fn parse_rel_root_and_charts() {
    assert!(matches!(parse_rel(""), DeezerPath::Root));
    assert!(matches!(parse_rel("/"), DeezerPath::Root));
    assert!(matches!(parse_rel("chart/tracks"), DeezerPath::ChartTracks));
    assert!(matches!(parse_rel("chart/albums"), DeezerPath::ChartAlbums));
    assert!(matches!(
        parse_rel("chart/artists"),
        DeezerPath::ChartArtists
    ));
    assert!(matches!(
        parse_rel("chart/playlists"),
        DeezerPath::ChartPlaylists
    ));
}

#[test]
fn parse_rel_numeric_leaves() {
    assert!(matches!(
        parse_rel("album/302127"),
        DeezerPath::Album(302127)
    ));
    assert!(matches!(parse_rel("artist/27"), DeezerPath::Artist(27)));
    assert!(matches!(
        parse_rel("playlist/2474689942"),
        DeezerPath::Playlist(2474689942)
    ));
    // non-numeric -> Unknown, no panic
    assert!(matches!(parse_rel("album/abc"), DeezerPath::Unknown));
    assert!(matches!(parse_rel("artist/"), DeezerPath::Unknown));
}

#[test]
fn parse_rel_search_is_decoded() {
    match parse_rel("search/daft%20punk") {
        DeezerPath::Search(q) => assert_eq!(q, "daft punk"),
        other => panic!("expected Search, got {other:?}"),
    }
    assert!(matches!(parse_rel("nimportequoi"), DeezerPath::Unknown));
}

#[test]
fn root_dirs_expose_the_structure() {
    let dirs = root_dirs("dz");
    let names: Vec<&str> = dirs.iter().map(|d| d.name.as_str()).collect();
    assert!(names.contains(&"Top albums"), "{names:?}");
    assert!(names.contains(&"Top artistes"), "{names:?}");
    assert!(names.contains(&"Sélections éditoriales"), "{names:?}");
    assert!(names.contains(&"Top titres"), "{names:?}");
    for d in &dirs {
        assert!(d.is_dir, "{} should be a dir", d.name);
        assert!(!d.is_audio);
        assert!(d.uri.starts_with("src://dz/"), "{}", d.uri);
    }
    let uris: Vec<&str> = dirs.iter().map(|d| d.uri.as_str()).collect();
    assert!(uris.contains(&"src://dz/chart/albums"));
    assert!(uris.contains(&"src://dz/chart/artists"));
    assert!(uris.contains(&"src://dz/chart/playlists"));
    assert!(uris.contains(&"src://dz/chart/tracks"));
}

#[test]
fn dir_entry_builds_a_folder() {
    let d = dir_entry("dz", "chart/albums", "Top albums");
    let expected = BrowseEntry {
        name: "Top albums".to_string(),
        uri: "src://dz/chart/albums".to_string(),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    };
    assert_eq!(d.name, expected.name);
    assert_eq!(d.uri, expected.uri);
    assert_eq!(d.is_dir, expected.is_dir);
    assert_eq!(d.is_audio, expected.is_audio);
    assert_eq!(d.size, expected.size);
    assert_eq!(d.format, expected.format);
}

#[test]
fn album_dir_artist_dash_title() {
    let a = json!({
        "id": 302127,
        "title": "Discovery",
        "artist": {"id": 27, "name": "Daft Punk"}
    });
    let d = album_dir("dz", &a).unwrap();
    assert_eq!(d.name, "Daft Punk — Discovery");
    assert_eq!(d.uri, "src://dz/album/302127");
    assert!(d.is_dir);
    assert!(!d.is_audio);
    // no id -> rejected
    assert!(album_dir("dz", &json!({"title": "x"})).is_none());
    // no artist -> bare title
    let d2 = album_dir("dz", &json!({"id": 1, "title": "Solo"})).unwrap();
    assert_eq!(d2.name, "Solo");
}

#[test]
fn artist_dir_name_and_uri() {
    let a = json!({"id": 27, "name": "Daft Punk", "nb_album": 12});
    let d = artist_dir("dz", &a).unwrap();
    assert_eq!(d.name, "Daft Punk");
    assert_eq!(d.uri, "src://dz/artist/27");
    assert!(d.is_dir);
    assert!(artist_dir("dz", &json!({"name": "x"})).is_none());
}

#[test]
fn playlist_dir_title_count_author() {
    let p = json!({
        "id": 2474689942u64,
        "title": "Les hits de Noël 2026",
        "nb_tracks": 100,
        "user": {"name": "Alexandre - Pop & Hits Editor"}
    });
    let d = playlist_dir("dz", &p).unwrap();
    assert_eq!(
        d.name,
        "Les hits de Noël 2026 — 100 titres (Alexandre - Pop & Hits Editor)"
    );
    assert_eq!(d.uri, "src://dz/playlist/2474689942");
    assert!(d.is_dir);
    // no user -> no parenthesis
    let d2 = playlist_dir("dz", &json!({"id": 5, "title": "Mix", "nb_tracks": 12})).unwrap();
    assert_eq!(d2.name, "Mix — 12 titres");
    assert!(playlist_dir("dz", &json!({"title": "x"})).is_none());
}
