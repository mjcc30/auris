use super::client::format_id_for;
use super::*;
use auris_core::Codec;
use serde_json::json;

// Struct literal, not QobuzClient::new: a literal passed to a
// credential-named function parameter is flagged by CodeQL
// (struct field init is not).
fn mock_client(api_base: &str) -> QobuzClient {
    QobuzClient {
        api_base: api_base.trim_end_matches('/').to_string(),
        app_id: "1".to_string(),
        app_secret: "xx".to_string(),
        user: "u".to_string(),
        password: "p".to_string(),
        format_id: format_id_for("hires"),
        session: std::sync::Arc::new(std::sync::Mutex::new(None)),
        preset_token: false,
        web_pair: Default::default(),
    }
}

fn client() -> QobuzClient {
    mock_client("http://localhost")
}

#[test]
fn parse_album_tracks() {
    let album = json!({
        "id": 999,
        "title": "Kind of Blue",
        "maximum_sampling_rate": 192.0,
        "maximum_bit_depth": 24.0,
        "artist": {"name": "Miles Davis"},
        "tracks": {"items": [
            {"id": 1, "title": "So What", "track_number": 1, "duration": 545.0,
             "artist": {"name": "Miles Davis"}},
            {"id": 2, "title": "Freddie Freeloader", "track_number": 2, "duration": 592.0}
        ]}
    });
    let tracks = album_tracks("q1", &album);
    assert_eq!(tracks.len(), 2);
    assert!(tracks[0].uri.ends_with("/track/1"), "{}", tracks[0].uri);
    assert!(tracks[0].name.contains("Miles Davis"));
    assert!(tracks[0].name.contains("09:05"));
    assert!(tracks[0].is_audio);
    match tracks[0].format.unwrap() {
        AudioFormat::Pcm {
            sample_rate, bits, ..
        } => {
            assert_eq!(sample_rate, 192000);
            assert_eq!(bits, 24);
        }
        _ => panic!("attendu PCM"),
    }
    // #714: tags kept for the player, the album comes from the parent
    let m = tracks[1].meta.clone().unwrap();
    assert_eq!(m.title, "Freddie Freeloader");
    assert_eq!(m.artist, "Miles Davis");
    assert_eq!(m.album, "Kind of Blue");
    assert_eq!(m.track_number, Some(2));
    assert_eq!(m.duration_secs, Some(592.0));
    assert_eq!(
        m.external_url.as_deref(),
        Some("https://open.qobuz.com/track/2")
    );
}

#[test]
fn album_without_format_fields_shows_no_guessed_format_580() {
    // Was a made-up 16/44.1 badge: no format is better than a wrong one.
    let album = json!({"id": 9, "title": "Bare",
        "tracks": {"items": [{"id": 1, "title": "A"}]}});
    assert_eq!(album_tracks("q1", &album)[0].format, None);
}

#[test]
fn rate_hz_reads_khz_and_hz_714() {
    assert_eq!(rate_hz(96.0), 96000);
    assert_eq!(rate_hz(44.1), 44100);
    assert_eq!(rate_hz(192000.0), 192000);
}

#[test]
fn track_meta_version_and_album_artist_fallback_714() {
    let t = json!({"id": 5, "title": "Chop Suey!", "version": "Live",
        "album": {"title": "Toxicity", "artist": {"name": "System of a Down"}}});
    let m = track_meta(&t, None);
    assert_eq!(m.title, "Chop Suey! (Live)");
    assert_eq!(m.artist, "System of a Down");
    assert_eq!(m.album, "Toxicity");
    assert_eq!(m.duration_secs, None);
}

#[test]
fn root_listing_dirs() {
    let entries = list_sync(&client(), "q1", "").unwrap();
    assert_eq!(entries.len(), 4);
    assert!(entries.iter().all(|e| e.is_dir));
    assert!(entries[0].uri.ends_with("/discover"));
    assert!(entries[1].uri.ends_with("/magazine"));
    assert!(entries[2].uri.ends_with("/favorites"));
    assert!(entries[3].uri.ends_with("/playlists"));
}

#[test]
fn discover_and_favorites_and_magazine_dirs() {
    let d = list_sync(&client(), "q1", "discover").unwrap();
    assert_eq!(d.len(), DISCOVER_SECTIONS.len() + 3);
    assert!(d.iter().all(|e| e.is_dir));
    assert!(
        d.iter()
            .any(|e| e.uri.ends_with("/discover/followed-releases"))
    );
    assert!(d.iter().any(|e| e.uri.ends_with("/discover/playlists")));
    assert!(d.iter().any(|e| e.uri.ends_with("/discover/tags")));
    let f = list_sync(&client(), "q1", "favorites").unwrap();
    assert_eq!(f.len(), 7);
    assert!(f.iter().any(|e| e.uri.ends_with("/favorites/labels")));
    assert!(f.iter().any(|e| e.uri.ends_with("/favorites/articles")));
    let m = list_sync(&client(), "q1", "magazine").unwrap();
    assert_eq!(m.len(), 2);
    assert!(m[0].uri.ends_with("/magazine/stories"));
    let s = list_sync(&client(), "q1", "magazine/stories").unwrap();
    assert_eq!(s.len(), STORY_SECTIONS.len());
}

#[test]
fn unknown_path_err() {
    assert!(list_sync(&client(), "q1", "nimportequoi").is_err());
    assert!(list_sync(&client(), "q1", "discover/nimportequoi").is_err());
}

#[test]
fn items_of_nested_and_top_level() {
    let nested = json!({"albums": {"items": [{"id": 1}]}});
    assert_eq!(items_of(&nested, "albums").len(), 1);
    let top = json!({"items": [{"id": "a"}, {"id": "b"}], "has_more": false});
    assert_eq!(items_of(&top, "albums").len(), 2);
    assert!(items_of(&json!({}), "albums").is_empty());
}

#[test]
fn artist_name_of_shapes() {
    assert_eq!(artist_name_of(&json!({"artist": {"name": "A"}})), "A");
    assert_eq!(artist_name_of(&json!({"artists": [{"name": "B"}]})), "B");
    assert_eq!(artist_name_of(&json!({"performer": {"name": "C"}})), "C");
    assert_eq!(artist_name_of(&json!({"title": "x"})), "");
}

#[test]
fn image_of_shapes() {
    assert_eq!(
        image_of(&json!({"image": {"small": "s", "large": "L"}})).as_deref(),
        Some("L")
    );
    assert_eq!(
        image_of(&json!({"image": "https://cdn/x.jpg"})).as_deref(),
        Some("https://cdn/x.jpg")
    );
    assert_eq!(
        image_of(&json!({"picture": "https://cdn/p.jpg"})).as_deref(),
        Some("https://cdn/p.jpg")
    );
    assert_eq!(image_of(&json!({"id": 1})), None);
}

#[test]
fn playlist_image_of_prefers_images300() {
    let p = json!({"images300": ["https://cdn/300.jpg"], "image": {"rectangle": "https://cdn/rect.jpg"}});
    assert_eq!(
        playlist_image_of(&p).as_deref(),
        Some("https://cdn/300.jpg")
    );
    let p2 = json!({"image": {"rectangle": "https://cdn/rect.jpg"}});
    assert_eq!(
        playlist_image_of(&p2).as_deref(),
        Some("https://cdn/rect.jpg")
    );
}

#[test]
fn album_dir_discover_shape() {
    // discover/* items: string id, artists[] array, version, image object
    let a = json!({
        "id": "cyvigaa8g24sa", "title": "Dune", "version": "Live",
        "artists": [{"id": 7, "name": "Hans Zimmer"}],
        "image": {"large": "https://cdn/dune.jpg"}
    });
    let e = album_dir("q1", &a);
    assert_eq!(e.name, "Dune (Live) — Hans Zimmer");
    assert!(e.uri.ends_with("/album/cyvigaa8g24sa"), "{}", e.uri);
    assert!(e.is_dir);
}

#[test]
fn playlist_dir_owner_and_name() {
    let p =
        json!({"id": 504746, "name": "An Introduction to Qobuz", "owner": {"name": "Qobuz UK"}});
    assert_eq!(
        playlist_dir("q1", &p, true).unwrap().name,
        "An Introduction to Qobuz — Qobuz UK"
    );
    assert_eq!(
        playlist_dir("q1", &p, false).unwrap().name,
        "An Introduction to Qobuz"
    );
    assert!(
        playlist_dir("q1", &p, false)
            .unwrap()
            .uri
            .ends_with("/playlist/504746")
    );
    assert!(playlist_dir("q1", &json!({"name": "x"}), false).is_none());
}

#[test]
fn tag_name_from_name_json() {
    let tag = json!({"slug": "best-of", "name_json": "{\"fr\": \"Best of\", \"en\": \"Best of EN\"}", "is_discover": true});
    assert_eq!(tag_name(&tag), "Best of");
    let en_only = json!({"slug": "hires", "name_json": "{\"en\": \"Hi-Res\"}"});
    assert_eq!(tag_name(&en_only), "Hi-Res");
    let no_json = json!({"slug": "rock"});
    assert_eq!(tag_name(&no_json), "rock");
}

#[test]
fn story_entry_non_audio() {
    let s = json!({"id": "ABC123", "title": "Qobuzissime : AMG", "image": "https://cdn/story.jpg", "section_slugs": ["/news"]});
    let e = story_entry("q1", &s).unwrap();
    assert_eq!(e.name, "Qobuzissime : AMG");
    assert!(!e.is_audio && !e.is_dir);
    assert!(e.uri.ends_with("/story/ABC123"));
    assert!(story_entry("q1", &json!({"title": "x"})).is_none());
}

#[test]
fn story_bucket_priority() {
    assert_eq!(
        story_bucket(&json!({"section_slugs": ["/news/editor-picks", "/news"]})),
        "editor-picks"
    );
    assert_eq!(
        story_bucket(&json!({"section_slugs": ["/news/music-news"]})),
        "news"
    );
    assert_eq!(
        story_bucket(&json!({"section_slugs": ["/hi-fi/testing-ground"]})),
        "hi-fi"
    );
    assert_eq!(
        story_bucket(&json!({"section_slugs": ["/interviews"]})),
        "interviews"
    );
    assert_eq!(story_bucket(&json!({"section_slugs": ["/weird"]})), "other");
    assert_eq!(story_bucket(&json!({})), "other");
}

#[test]
fn dedup_entries_by_uri() {
    let a = album_dir("q1", &json!({"id": "1", "title": "A"}));
    let b = album_dir("q1", &json!({"id": "2", "title": "B"}));
    let c = album_dir("q1", &json!({"id": "1", "title": "A2"}));
    let merged = dedup_entries(vec![a, b, c]);
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].name, "A");
}

#[test]
fn track_format_fields() {
    let t = json!({"maximum_sampling_rate": 192.0, "maximum_bit_depth": 24.0});
    match track_format(&t).unwrap() {
        AudioFormat::Pcm {
            sample_rate, bits, ..
        } => {
            assert_eq!((sample_rate, bits), (192000, 24));
        }
        _ => panic!("attendu PCM"),
    }
    // fallback on the nested album
    let t2 = json!({"album": {"maximum_sampling_rate": 96.0, "maximum_bit_depth": 24.0}});
    match track_format(&t2).unwrap() {
        AudioFormat::Pcm { sample_rate, .. } => assert_eq!(sample_rate, 96000),
        _ => panic!("attendu PCM"),
    }
    assert!(track_format(&json!({"id": 1})).is_none());
}

#[test]
fn stream_format_carries_the_codec_727() {
    let codec = |v: serde_json::Value| match stream_format(&v) {
        Some(AudioFormat::Pcm {
            sample_rate,
            bits,
            codec,
            ..
        }) => (sample_rate, bits, codec),
        other => panic!("attendu PCM, obtenu {other:?}"),
    };
    let hires = json!({"format_id": 27, "sampling_rate": 192.0, "bit_depth": 24});
    assert_eq!(codec(hires), (192000, 24, Some(Codec::Flac)));
    let mp3 = json!({"format_id": 5, "sampling_rate": 44.1, "bit_depth": 16});
    assert_eq!(codec(mp3).2, Some(Codec::Mp3));
    let mime = json!({"mime_type": "audio/flac", "sampling_rate": 96.0, "bit_depth": 24});
    assert_eq!(codec(mime).2, Some(Codec::Flac));
    // no rate/depth: no format invented, even with a format_id (#780)
    assert!(stream_format(&json!({"format_id": 27})).is_none());
}

#[test]
fn playlist_track_entry_named_like_web_player() {
    // flat playlist track item (playlist/get?extra=tracks)
    let t = json!({
        "id": 11, "title": "Your Freedom Is the End of Me", "position": 1,
        "performer": {"name": "Melanie De Biasio"}, "duration": 230.0,
        "maximum_sampling_rate": 48000.0, "maximum_bit_depth": 24.0,
        "album": {"image": {"large": "https://cdn/a.jpg"}}
    });
    let e = playlist_track_entry("q1", &t).unwrap();
    assert_eq!(
        e.name,
        "1. Melanie De Biasio — Your Freedom Is the End of Me (03:50)"
    );
    assert!(e.uri.ends_with("/track/11"));
    assert!(e.is_audio);
    let m = e.meta.clone().unwrap();
    assert_eq!(m.title, "Your Freedom Is the End of Me");
    assert_eq!(m.artist, "Melanie De Biasio");
    match e.format.unwrap() {
        AudioFormat::Pcm {
            sample_rate, bits, ..
        } => assert_eq!((sample_rate, bits), (48000, 24)),
        _ => panic!("attendu PCM"),
    }
    // nested inside "track"
    let nested = json!({"track": {"id": 12, "title": "Hey Now", "duration": 5.0}});
    let e2 = playlist_track_entry("q1", &nested).unwrap();
    assert!(e2.name.contains("Hey Now (00:05)"), "{}", e2.name);
    assert!(e2.format.is_none());
}

/// Minimal sequential HTTP mock: answers one request per route, in order.
pub(super) fn mock_qobuz_server(
    routes: Vec<(&'static str, &'static str)>,
) -> (String, std::thread::JoinHandle<()>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let h = std::thread::spawn(move || {
        for (needle, body) in routes {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 65536];
            let n = sock.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(req.contains(needle), "attendu {needle} dans {req}");
            let resp = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).unwrap();
        }
    });
    (format!("http://127.0.0.1:{port}/api.json/0.2"), h)
}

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

#[test]
fn source_kind_serde() {
    let src: Source = serde_json::from_str(
        r#"{"id":"q","name":"Qobuz","enabled":true,"kind":"qobuz","user":"u","password":"p"}"#,
    )
    .unwrap();
    match &src.kind {
        SourceKind::Qobuz {
            quality, api_base, ..
        } => {
            assert_eq!(quality, "hires", "quality par défaut");
            assert!(api_base.is_none());
        }
        _ => panic!("attendu Qobuz"),
    }
    let s = serde_json::to_string(&src).unwrap();
    assert!(s.contains(r#""kind":"qobuz""#), "{s}");
}
