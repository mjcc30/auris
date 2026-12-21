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
    // and names the album in the header of its view (#852)
    assert_eq!((e.year, e.artist.as_deref()), (Some(1987), None));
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
    assert_eq!(e.year, None);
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
    assert!(read_page("u", reqwest::StatusCode::OK, html.clone()).is_ok());
    assert!(read_page("u", reqwest::StatusCode::NOT_FOUND, html).is_err());
}

/// An embed page whose `__NEXT_DATA__` also carries the web player session,
/// as measured on open.spotify.com/embed 2026-12-21 (#852).
fn page_with_session(entity: serde_json::Value, token: Option<&str>) -> String {
    let session = match token {
        Some(t) => serde_json::json!({"accessToken": t, "isAnonymous": true}),
        None => serde_json::json!({}),
    };
    let data = serde_json::json!({"props": {"pageProps": {"state": {
        "settings": {"session": session}, "data": {"entity": entity}}}}});
    format!("<html><script id=\"__NEXT_DATA__\" type=\"application/json\">{data}</script></html>")
}

fn album_embed(token: Option<&str>) -> String {
    page_with_session(
        serde_json::json!({"type": "album", "name": "Scorpion", "trackList": [
            {"uri": "spotify:track:a1", "title": "T1", "subtitle": "Drake", "duration": 1,
             "entityType": "track", "audioPreview": {"url": "https://p.scdn.co/mp3-preview/a1"}}
        ]}),
        token,
    )
}

fn web_entity(kind: LinkKind) -> SpotifyEntity {
    let track = |uri: &str| SpotifyTrack {
        title: "T".into(),
        artists: vec!["Drake".into()],
        album: Some("Scorpion".into()),
        duration_ms: 1,
        uri: uri.into(),
        year: None,
        audio_preview_url: None,
        cover_url: None,
    };
    SpotifyEntity {
        kind,
        name: "web".into(),
        tracks: vec![track("spotify:track:a1"), track("spotify:track:a2")],
        cover_url: None,
        artist: None,
        year: None,
    }
}

#[test]
fn reads_the_session_token_of_the_embed_page_852() {
    // Nuclear's spotify-account-sync reads state.settings.session.accessToken
    let html = album_embed(Some("BQ-anon"));
    assert_eq!(
        session_token(&next_data(&html).unwrap()).as_deref(),
        Some("BQ-anon")
    );
    assert_eq!(session_token(&next_data(&album_embed(None)).unwrap()), None);
    let empty = album_embed(Some(""));
    assert_eq!(session_token(&next_data(&empty).unwrap()), None);
}

#[test]
fn lists_use_the_web_api_with_the_embed_token_852() {
    let album = link(LinkKind::Album).unwrap();
    let e = fetch_with(
        &album,
        |_| Ok(album_embed(Some("BQ-anon"))),
        |l, token| {
            assert_eq!(token, "BQ-anon");
            Ok(web_entity(l.kind))
        },
    )
    .unwrap();
    assert_eq!((e.name.as_str(), e.tracks.len()), ("web", 2));
    // the 30 s previews of the embed page survive (the web API has none)
    assert_eq!(
        e.tracks[0].audio_preview_url.as_deref(),
        Some("https://p.scdn.co/mp3-preview/a1")
    );
    assert_eq!(e.tracks[1].audio_preview_url, None);
}

#[test]
fn the_embed_page_is_the_fallback_852() {
    let album = link(LinkKind::Album).unwrap();
    // web API refused: the embed page already read is used, no second download
    let mut downloads = 0;
    let e = fetch_with(
        &album,
        |_| {
            downloads += 1;
            Ok(album_embed(Some("BQ-anon")))
        },
        |_, _| Err(AurisError::other("HTTP 429")),
    )
    .unwrap();
    assert_eq!(
        (e.name.as_str(), e.tracks.len(), downloads),
        ("Scorpion", 1, 1)
    );
    // no token on the page: the web API is not called
    let e = fetch_with(&album, |_| Ok(album_embed(None)), |_, _| unreachable!()).unwrap();
    assert_eq!(e.name, "Scorpion");
    // a track keeps the embed page
    let track = link(LinkKind::Track).unwrap();
    let html = page_with_session(
        serde_json::json!({"type": "track", "name": "x", "uri": "spotify:track:t1"}),
        Some("BQ-anon"),
    );
    let e = fetch_with(&track, |_| Ok(html.clone()), |_, _| unreachable!()).unwrap();
    assert_eq!(e.kind, LinkKind::Track);
}

/// Live check of the embed page format: `cargo test -p auris-sources -- --ignored spotify`.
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
