//! QobuzClient behaviour against a minimal sequential mock server.

use super::super::*;
use super::*;

const LOGIN_OK: &str = r#"{"user_auth_token":"T","user":{"id":42}}"#;

#[test]
fn http_stat_track_reads_track_get_714() {
    let (base, h) = mock_qobuz_server(vec![
        ("/user/login", LOGIN_OK),
        (
            "/track/get?track_id=77",
            r#"{"id":77,"title":"Aerials","performer":{"name":"System of a Down"},"duration":235,"track_number":14,"maximum_sampling_rate":44.1,"maximum_bit_depth":16,"album":{"title":"Toxicity","image":{"large":"https://cdn/t.jpg"}}}"#,
        ),
    ]);
    let client = mock_client(&base);
    let e = stat_sync(&client, "q1", "track/77").unwrap().unwrap();
    assert!(e.uri.ends_with("/track/77") && e.is_audio && !e.is_dir);
    let m = e.meta.unwrap();
    assert_eq!(
        (m.title.as_str(), m.album.as_str()),
        ("Aerials", "Toxicity")
    );
    assert!(matches!(
        e.format,
        Some(AudioFormat::Pcm {
            sample_rate: 44100,
            bits: 16,
            ..
        })
    ));
    h.join().unwrap();
    // other paths keep the parent-listing fallback
    assert!(stat_sync(&client, "q1", "album/1").unwrap().is_none());
}

#[test]
fn http_discover_section_album_cards() {
    let (base, h) = mock_qobuz_server(vec![
        ("/user/login", LOGIN_OK),
        (
            "/discover/newReleases",
            r#"{"items":[{"id":"abc123","title":"Dune","version":"Live","artists":[{"id":7,"name":"Hans Zimmer"}],"image":{"large":"https://cdn/d.jpg"},"track_count":12}],"has_more":false}"#,
        ),
    ]);
    let client = mock_client(&base);
    let entries = list_sync(&client, "q1", "discover/new-releases").unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "Dune (Live) — Hans Zimmer");
    assert!(entries[0].uri.ends_with("/album/abc123"));
    h.join().unwrap();
}

#[test]
fn http_discover_tags_as_qobuz_writes_them_1152() {
    // /playlist/getTags writes `is_discover` and `position` as texts; a
    // boolean and a number are read too
    let (base, h) = mock_qobuz_server(vec![
        ("/user/login", LOGIN_OK),
        (
            "/playlist/getTags",
            r#"{"tags":[
                {"slug":"new-year","is_discover":"true","position":"10","name_json":"{\"en\":\"New Year\"}"},
                {"slug":"hidden","is_discover":"false","position":"1"},
                {"slug":"focus","is_discover":"true","position":"2"},
                {"slug":"unplaced","is_discover":"true"},
                {"slug":"older","is_discover":true,"position":3},
                {"slug":"off","is_discover":false}]}"#,
        ),
        // the web player filters with `tags`
        (
            "tags=focus",
            r#"{"items":[{"id":1,"name":"Calm","owner":{"name":"Qobuz"}}]}"#,
        ),
    ]);
    let client = mock_client(&base);
    let tags = list_sync(&client, "q1", "discover/tags").unwrap();
    let names: Vec<&str> = tags.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["focus", "older", "New Year", "unplaced"]);
    let lists = list_sync(&client, "q1", "discover/tag/focus").unwrap();
    assert!(lists[0].uri.ends_with("/playlist/1"), "{}", lists[0].uri);
    h.join().unwrap();
}

#[test]
fn http_a_tag_filters_the_featured_playlists_too_1152() {
    let (base, h) = mock_qobuz_server(vec![
        ("/user/login", LOGIN_OK),
        ("/discover/playlists", "not an answer"),
        (
            "/playlist/getFeatured?type=editor-picks&limit=50&tags=focus",
            r#"{"playlists":{"items":[{"id":2,"name":"Deep","owner":{"name":"Qobuz"}}]}}"#,
        ),
    ]);
    let client = mock_client(&base);
    let lists = list_sync(&client, "q1", "discover/tag/focus").unwrap();
    assert!(lists[0].uri.ends_with("/playlist/2"), "{}", lists[0].uri);
    h.join().unwrap();
}

#[test]
fn http_search_gives_albums_artists_and_tracks_1159() {
    let (base, h) = mock_qobuz_server(vec![
        ("/user/login", LOGIN_OK),
        (
            // no `type`: the request line ends here
            "/catalog/search?query=miles&limit=20 ",
            r#"{"albums":{"items":[{"id":"al1","title":"Kind of Blue","artist":{"name":"Miles Davis"}}]},"artists":{"items":[{"id":3,"name":"Miles Davis"}]},"tracks":{"items":[{"id":11,"title":"So What","performer":{"name":"Miles Davis"},"duration":545}]}}"#,
        ),
        ("/story/search", r#"{"stories":{"items":[]}}"#),
    ]);
    let client = mock_client(&base);
    let found = list_sync(&client, "q1", "search/miles").unwrap();
    let uris: Vec<&str> = found.iter().map(|e| e.uri.as_str()).collect();
    assert_eq!(
        uris,
        [
            "src://q1/album/al1",
            "src://q1/artist/3",
            "src://q1/track/11"
        ]
    );
    h.join().unwrap();
}

#[test]
fn http_playlist_tracks_named() {
    let (base, h) = mock_qobuz_server(vec![
        ("/user/login", LOGIN_OK),
        (
            "/playlist/get",
            r#"{"name":"An Introduction to Qobuz","images300":["https://cdn/p.jpg"],"tracks":{"items":[{"track":{"id":11,"title":"So What","performer":{"name":"Miles Davis"},"duration":545,"position":1,"maximum_sampling_rate":192000.0,"maximum_bit_depth":24.0,"album":{"image":{"large":"https://cdn/a.jpg"}}}}]}}"#,
        ),
    ]);
    let client = mock_client(&base);
    let entries = list_sync(&client, "q1", "playlist/504746").unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "1. Miles Davis — So What (09:05)");
    assert!(entries[0].uri.ends_with("/track/11"));
    h.join().unwrap();
}

#[test]
fn http_favorites_labels_via_get_user_favorites() {
    let (base, h) = mock_qobuz_server(vec![
        ("/user/login", LOGIN_OK),
        (
            "/favorite/getUserFavorites",
            r#"{"labels":{"items":[{"id":5,"name":"Nonesuch"}]},"user":{"id":42}}"#,
        ),
    ]);
    let client = mock_client(&base);
    let entries = list_sync(&client, "q1", "favorites/labels").unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "Nonesuch");
    assert!(entries[0].uri.ends_with("/label/5"));
    h.join().unwrap();
}

#[test]
fn http_magazine_awards_then_albums() {
    let (base, h) = mock_qobuz_server(vec![
        ("/user/login", LOGIN_OK),
        (
            "/award/explore",
            r#"{"items":[{"id":"aw1","name":"Qobuzissime","image":null,"magazine":{"name":"Qobuz"}}]}"#,
        ),
        (
            "/award/getAlbums",
            r#"{"items":[{"id":"al1","title":"The Meeting","artist":{"name":"AMG"},"image":{"large":"https://cdn/m.jpg"}}]}"#,
        ),
    ]);
    let client = mock_client(&base);
    let awards = list_sync(&client, "q1", "magazine/awards").unwrap();
    assert_eq!(awards.len(), 1);
    assert_eq!(awards[0].name, "Qobuzissime");
    assert!(awards[0].uri.ends_with("/award/aw1"));
    let albums = list_sync(&client, "q1", "award/aw1").unwrap();
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].name, "The Meeting — AMG");
    h.join().unwrap();
}

#[test]
fn http_album_get_sans_extra_invalide_538() {
    // #538: /album/get rejects extra=tracks with HTTP 400 (accepted:
    // albumsFromSameArtist, focus, focusAll, track_ids) — tracks are
    // returned by default, so the query must not carry `extra`.
    let (base, h) = mock_qobuz_server(vec![
        ("/user/login", LOGIN_OK),
        (
            "/album/get?album_id=abc&limit=200",
            r#"{"id":"abc","title":"Dune","tracks":{"items":[{"id":1,"title":"So What","duration":545.0}]}}"#,
        ),
    ]);
    let client = mock_client(&base);
    let entries = list_sync(&client, "q1", "album/abc").unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].uri.ends_with("/track/1"), "{}", entries[0].uri);
    h.join().unwrap();
}
