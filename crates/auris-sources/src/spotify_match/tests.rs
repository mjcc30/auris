use super::rules::tests::{RICK, copy, want};
use super::*;

/// `cargo test -p auris-sources -- --ignored live_archive`.
#[tokio::test]
#[ignore = "network: archive.org"]
async fn live_archive_finds_a_track() {
    let mut s = auris_core::Source::new_local("ar", "/tmp");
    s.id = "ar".into();
    s.kind = SourceKind::Archive;
    let m = SourcesManager::new(vec![s]).unwrap();
    let w = want("All I Want", &["Joni Mitchell"], 0);
    let uri = find(&m, &w).await;
    assert!(
        uri.is_some_and(|u| u.starts_with("src://ar/file/")),
        "{w:?}"
    );
}

/// Live check with yt-dlp (`AURIS_YTDLP`):
/// `cargo test -p auris-sources -- --ignored live_youtube`.
#[tokio::test]
#[ignore = "network: open.spotify.com and YouTube, needs yt-dlp"]
async fn live_youtube_finds_a_spotify_track() {
    let mut s = auris_core::Source::new_local("yt", "/tmp");
    s.id = "yt".into();
    s.kind = serde_json::from_value(serde_json::json!({"kind": "youtube"})).unwrap();
    let m = SourcesManager::new(vec![s]).unwrap();
    let link = crate::spotify_link::parse_link("spotify:track:4cOdK2wGLETKBW3PvgPWqT").unwrap();
    let e = tokio::task::spawn_blocking(move || crate::spotify_link::fetch(&link))
        .await
        .unwrap()
        .unwrap();
    let uri = find(&m, &e.tracks[0]).await;
    assert!(uri.is_some_and(|u| u.starts_with("src://yt/video/")));
}

#[test]
fn pick_skips_folders_and_other_files() {
    let w = want(RICK, &["Rick Astley"], 0);
    let entry = |name: &str, is_audio, is_dir| BrowseEntry {
        name: name.into(),
        uri: format!("src://q/{name}/{is_dir}"),
        is_dir,
        size: None,
        format: None,
        is_audio,
        meta: None,
    };
    let name = format!("Rick Astley - {RICK}");
    let found = pick(
        &w,
        "q",
        vec![
            entry(&name, false, true),
            entry(&name, false, false),
            entry("Rick Astley - Together Forever", true, false),
            entry(&name, true, false),
        ],
    );
    assert_eq!(found, Some(format!("src://q/{name}/false")));
    assert_eq!(pick(&w, "q", vec![entry(&name, true, true)]), None);
}

#[test]
fn queue_tracks_take_the_library_copy_or_wait_for_playback() {
    let entity = SpotifyEntity {
        kind: LinkKind::Album,
        name: "Hits".into(),
        tracks: vec![
            SpotifyTrack {
                album: Some("Hits".into()),
                ..want(RICK, &["Rick Astley"], 213_000)
            },
            SpotifyTrack {
                uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT".into(),
                album: Some("Hits".into()),
                ..want("Together Forever", &["Rick Astley", "Guest"], 205_500)
            },
            SpotifyTrack {
                uri: String::new(),
                ..want("No URI", &["X"], 0)
            },
        ],
    };
    let library = [
        copy("Rick Astley", "Together Forever (Live)", Some(205.0)),
        copy("Rick Astley", RICK, Some(213.0)),
    ];
    let queried = std::cell::RefCell::new(Vec::new());
    let tracks = queue_tracks(&entity, |q| {
        queried.borrow_mut().push(q.to_string());
        library.to_vec()
    });
    assert_eq!(
        queried.into_inner(),
        [
            "Rick Astley never gonna give you up",
            "Rick Astley together forever"
        ]
    );
    assert_eq!(tracks.len(), 2, "a track without URI is skipped");
    assert_eq!(tracks[0].uri, library[1].uri);
    let t = &tracks[1];
    assert_eq!(t.uri, "spotify:track:4cOdK2wGLETKBW3PvgPWqT");
    assert_eq!(
        (
            t.title.as_str(),
            t.artist.as_str(),
            t.album_artist.as_str(),
            t.album.as_str()
        ),
        (
            "Together Forever",
            "Rick Astley, Guest",
            "Rick Astley",
            "Hits"
        )
    );
    assert_eq!(t.duration_secs, Some(205.5));
    assert_eq!(
        t.external_url.as_deref(),
        Some("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT")
    );
    let bare = spotify_track(&want("Bare", &[], 0));
    assert_eq!(
        (bare.artist.as_str(), bare.duration_secs),
        ("Artiste inconnu", None)
    );
}

#[tokio::test]
async fn playable_uri_is_cached_and_dropped_when_it_fails() {
    let m = SourcesManager::new(vec![]).unwrap();
    let uri = "spotify:track:4cOdK2wGLETKBW3PvgPWqT";
    m.spotify_cache
        .lock()
        .unwrap()
        .insert(uri.into(), "src://gone/x.flac".into());
    assert_eq!(playable_uri(&m, uri).await.unwrap(), "src://gone/x.flac");
    assert!(m.open_uri(uri).await.is_err(), "the source is gone");
    assert!(m.spotify_cache.lock().unwrap().is_empty());
    // only tracks are played
    let album = "spotify:album:4cOdK2wGLETKBW3PvgPWqT";
    assert!(matches!(
        playable_uri(&m, album).await,
        Err(AurisError::InvalidUri(_))
    ));
}
