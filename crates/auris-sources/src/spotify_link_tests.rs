use super::*;

const ID: &str = "4cOdK2wGLETKBW3PvgPWqT";

fn link(kind: LinkKind) -> Option<SpotifyLink> {
    Some(SpotifyLink {
        kind,
        id: ID.into(),
    })
}

#[test]
fn parses_web_links_and_uris() {
    let url = format!("https://open.spotify.com/track/{ID}");
    assert_eq!(parse_link(&url), link(LinkKind::Track));
    let url = format!("https://open.spotify.com/intl-fr/album/{ID}?si=abc123");
    assert_eq!(parse_link(&url), link(LinkKind::Album));
    let url = format!("  https://open.spotify.com/embed/playlist/{ID}  ");
    assert_eq!(parse_link(&url), link(LinkKind::Playlist));
    assert_eq!(
        parse_link(&format!("spotify:artist:{ID}")),
        link(LinkKind::Artist)
    );
}

#[test]
fn rejects_other_links() {
    for bad in [
        format!("https://example.com/track/{ID}"),
        format!("https://open.spotify.com/show/{ID}"),
        "https://open.spotify.com/track/too-short".to_string(),
        "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPW-T".to_string(),
        format!("spotify:track:{ID}:extra"),
        format!("spotify:episode:{ID}"),
        String::new(),
    ] {
        assert_eq!(parse_link(&bad), None, "{bad}");
    }
}

fn page(entity: serde_json::Value) -> String {
    let data = serde_json::json!({"props": {"pageProps": {"state": {"data": {"entity": entity}}}}});
    format!("<html><script id=\"__NEXT_DATA__\" type=\"application/json\">{data}</script></html>")
}

#[test]
fn reads_a_track_page() {
    // visualIdentity.image measured on the live embed page 2026-12-20:
    // 64/300/640 px sources, the largest wins (#870)
    let html = page(serde_json::json!({
        "type": "track", "name": "Never Gonna Give You Up", "uri": "spotify:track:t1",
        "artists": [{"name": "Rick Astley"}, {"name": "Guest"}], "duration": 213560,
        "releaseDate": {"isoString": "1987-11-09T00:00:00Z"},
        "audioPreview": {"url": "https://p.scdn.co/mp3-preview/abc123", "format": "MP3_96"},
        "visualIdentity": {"image": [
            {"url": "https://img/64", "maxWidth": 64, "maxHeight": 64},
            {"url": "https://img/640", "maxWidth": 640, "maxHeight": 640},
            {"url": "https://img/300", "maxWidth": 300, "maxHeight": 300}
        ]}
    }));
    let e = parse_embed(&html).unwrap();
    assert_eq!(
        (e.kind, e.name.as_str()),
        (LinkKind::Track, "Never Gonna Give You Up")
    );
    assert_eq!(
        e.tracks,
        vec![SpotifyTrack {
            title: "Never Gonna Give You Up".into(),
            artists: vec!["Rick Astley".into(), "Guest".into()],
            album: None,
            duration_ms: 213560,
            uri: "spotify:track:t1".into(),
            year: Some(1987),
            audio_preview_url: Some("https://p.scdn.co/mp3-preview/abc123".into()),
            cover_url: Some("https://img/640".into()),
        }]
    );
    // the largest cover image is picked (#872)
    assert_eq!(e.cover_url.as_deref(), Some("https://img/640"));
}

#[test]
fn album_tracks_inherit_the_album_cover_870() {
    // measured 2026-12-20: an album embed's trackList entries carry no
    // image of their own; the album cover applies to every track
    let html = page(serde_json::json!({
        "type": "album", "name": "Whenever You Need Somebody",
        "visualIdentity": {"image": [
            {"url": "https://img/640", "maxWidth": 640, "maxHeight": 640}
        ]},
        "trackList": [
            {"uri": "spotify:track:a1", "title": "T1", "subtitle": "Rick Astley",
             "duration": 213573, "entityType": "track"},
            {"uri": "spotify:track:a2", "title": "T2", "subtitle": "Rick Astley",
             "duration": 200000, "entityType": "track"}
        ]
    }));
    let e = parse_embed(&html).unwrap();
    assert_eq!(e.tracks.len(), 2);
    assert_eq!(e.tracks[0].cover_url.as_deref(), Some("https://img/640"));
    assert_eq!(e.tracks[1].cover_url.as_deref(), Some("https://img/640"));
}

#[test]
fn playlist_tracks_get_no_cover_from_the_embed_870() {
    // measured 2026-12-20: the embed playlist page carries only the
    // playlist's own cover (coverArt / visualIdentity) — trackList entries
    // have no image. Per-track covers live on the public web page (#872),
    // so nothing is propagated here rather than the playlist cover.
    let html = page(serde_json::json!({
        "type": "playlist", "name": "Top",
        "coverArt": {"sources": [{"url": "https://img/pl"}]},
        "visualIdentity": {"image": [
            {"url": "https://img/pl640", "maxWidth": 640, "maxHeight": 640}
        ]},
        "trackList": [
            {"uri": "spotify:track:p1", "title": "VOGUE", "subtitle": "Don Toliver",
             "duration": 187906, "entityType": "track"}
        ]
    }));
    let e = parse_embed(&html).unwrap();
    assert_eq!(e.tracks[0].cover_url, None);
}

#[test]
fn no_visual_identity_means_no_cover_870() {
    let html = page(serde_json::json!({"type": "track", "name": "x", "uri": "spotify:track:t1"}));
    let e = parse_embed(&html).unwrap();
    assert_eq!(e.tracks[0].cover_url, None);
    // an empty image list is not a cover either
    let html = page(serde_json::json!({
        "type": "track", "name": "x", "uri": "spotify:track:t1",
        "visualIdentity": {"image": []}
    }));
    let e = parse_embed(&html).unwrap();
    assert_eq!(e.tracks[0].cover_url, None);
}

#[test]
fn reads_album_and_playlist_track_lists() {
    let html = page(serde_json::json!({
        "type": "album", "name": "Whenever You Need Somebody",
        "releaseDate": {"isoString": "1987-11-09T00:00:00Z"},
        "coverArt": {"sources": [
            {"url": "https://i.scdn.co/image/ab67616d0000b273aa", "width": 300, "height": 300},
            {"url": "https://i.scdn.co/image/ab67616d0000b273bb", "width": 640, "height": 640}
        ]},
        "trackList": [
            {"uri": "spotify:track:a1", "title": "Never Gonna Give You Up",
             "subtitle": "Rick Astley", "duration": 213573, "entityType": "track",
             "audioPreview": {"url": "https://p.scdn.co/mp3-preview/album1", "format": "MP3_96"}}
        ]
    }));
    let e = parse_embed(&html).unwrap();
    assert_eq!(e.kind, LinkKind::Album);
    assert_eq!(
        e.tracks[0].album.as_deref(),
        Some("Whenever You Need Somebody")
    );
    // the album's release date applies to its tracks (#833)
    assert_eq!(e.tracks[0].year, Some(1987));
    // each track carries its own audioPreview (#872)
    assert_eq!(
        e.tracks[0].audio_preview_url.as_deref(),
        Some("https://p.scdn.co/mp3-preview/album1")
    );
    // coverArt.sources is used when visualIdentity is absent (#872)
    assert_eq!(
        e.cover_url.as_deref(),
        Some("https://i.scdn.co/image/ab67616d0000b273bb")
    );

    // playlists join the artists with ",<no-break space>" and may hold episodes
    let html = page(serde_json::json!({
        "type": "playlist", "name": "Top", "trackList": [
            {"uri": "spotify:track:p1", "title": "VOGUE", "subtitle": "Don Toliver,\u{a0}Tame Impala",
             "duration": 187906, "entityType": "track",
             "audioPreview": {"url": "https://p.scdn.co/mp3-preview/pl1", "format": "MP3_96"}},
            {"uri": "spotify:episode:e1", "title": "Talk", "subtitle": "Host",
             "duration": 1000, "entityType": "episode"}
        ]
    }));
    let e = parse_embed(&html).unwrap();
    assert_eq!(e.tracks.len(), 1, "episodes are skipped");
    assert_eq!(e.tracks[0].artists, vec!["Don Toliver", "Tame Impala"]);
    assert_eq!(e.tracks[0].album, None);
    // a playlist has no release date to inherit
    assert_eq!(e.tracks[0].year, None);
    assert_eq!(
        e.tracks[0].audio_preview_url.as_deref(),
        Some("https://p.scdn.co/mp3-preview/pl1")
    );
    // no cover art in this minimal playlist page
    assert_eq!(e.cover_url, None);
}

#[test]
fn unexpected_page_is_an_error() {
    assert!(parse_embed("<html>no data</html>").is_err());
    assert!(parse_embed(&page(serde_json::json!({"type": "show", "name": "x"}))).is_err());
}

#[test]
fn embed_url_names_the_kind() {
    for (kind, path) in [
        (LinkKind::Track, "track"),
        (LinkKind::Album, "album"),
        (LinkKind::Playlist, "playlist"),
        (LinkKind::Artist, "artist"),
    ] {
        assert_eq!(
            embed_url(&link(kind).unwrap()),
            format!("https://open.spotify.com/embed/{path}/{ID}")
        );
    }
}

#[test]
fn refused_page_is_an_error() {
    let html = page(serde_json::json!({"type": "track", "name": "x"}));
    assert!(read_page("u", reqwest::StatusCode::OK, &html).is_ok());
    assert!(read_page("u", reqwest::StatusCode::NOT_FOUND, &html).is_err());
}

/// Live check of the embed page format: `cargo test -p auris-sources -- --ignored spotify`.
#[test]
fn album_header_carries_artist_and_year_852() {
    let html = page(serde_json::json!({
        "type": "album", "name": "Scorpion", "subtitle": "Drake",
        "releaseDate": {"isoString": "2018-06-29T00:00:00Z"},
        "trackList": []
    }));
    let e = parse_embed(&html).unwrap();
    assert_eq!(e.subtitle.as_deref(), Some("Drake"));
    assert_eq!(e.year, Some(2018));

    // the live embed has `releaseDate: null` for albums: no year, no panic
    let html = page(serde_json::json!({
        "type": "album", "name": "Scorpion", "subtitle": "Drake",
        "releaseDate": null, "trackList": []
    }));
    assert_eq!(parse_embed(&html).unwrap().year, None);
}

#[test]
fn playlist_subtitle_is_the_owner_and_artist_subtitle_is_dropped_852() {
    let html = page(serde_json::json!({
        "type": "playlist", "name": "Top", "subtitle": "Spotify", "trackList": []
    }));
    assert_eq!(
        parse_embed(&html).unwrap().subtitle.as_deref(),
        Some("Spotify")
    );
    // an artist page's subtitle is the literal "Top tracks", not a name
    let html = page(serde_json::json!({
        "type": "artist", "name": "Drake", "subtitle": "Top tracks", "trackList": []
    }));
    assert_eq!(parse_embed(&html).unwrap().subtitle, None);
}

#[test]
fn year_from_the_public_page_og_description_852() {
    let html = r#"<head><meta property="og:description" content="Drake · Album · 2018 · 25 songs"/></head>"#;
    assert_eq!(og_year(html), Some(2018));
    assert_eq!(og_year("<head></head>"), None);
    let no_year = r#"<meta property="og:description" content="Spotify · Playlist · 50 items"/>"#;
    assert_eq!(og_year(no_year), None);
}

#[test]
fn with_year_fills_the_entity_and_its_tracks_852() {
    let html = page(serde_json::json!({
        "type": "album", "name": "Scorpion", "releaseDate": null,
        "trackList": [{"uri": "spotify:track:a1", "title": "Survival", "subtitle": "Drake",
                       "duration": 1000, "entityType": "track"}]
    }));
    let mut e = parse_embed(&html).unwrap();
    assert_eq!(e.year, None);
    e.set_year(2018);
    assert_eq!(e.year, Some(2018));
    assert_eq!(e.tracks[0].year, Some(2018));
    // a year already known (embed or per track) is kept
    e.set_year(1999);
    assert_eq!(e.year, Some(2018));
}

#[test]
#[ignore = "network: open.spotify.com"]
fn live_embed_page_still_parses() {
    let e = fetch(&parse_link(&format!("https://open.spotify.com/track/{ID}")).unwrap()).unwrap();
    assert_eq!(e.kind, LinkKind::Track);
    assert_eq!(e.tracks[0].artists, vec!["Rick Astley"]);
    assert!(e.tracks[0].duration_ms > 200_000);
    // the public cover art is read from visualIdentity.image (#870)
    assert!(
        e.tracks[0]
            .cover_url
            .as_deref()
            .is_some_and(|u| u.starts_with("https://") && u.contains("spotifycdn.com")),
        "{:?}",
        e.tracks[0].cover_url
    );
}

#[test]
#[ignore = "network: open.spotify.com"]
fn live_album_header_852() {
    let l = parse_link("https://open.spotify.com/album/1ATL5GLyefJaxhQzSPVrLX").unwrap();
    let e = fetch_header(&l).unwrap();
    assert_eq!(e.subtitle.as_deref(), Some("Drake"));
    assert_eq!(e.year, Some(2018));
    assert_eq!(e.tracks.len(), 25);
    assert!(e.tracks.iter().all(|t| t.year == Some(2018)));
}
