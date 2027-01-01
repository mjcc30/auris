use std::sync::Arc;

use auris_core::{MatchOverrides, SourceKind};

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
    let uri = search::find(&m, &w).await.ok();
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
    let uri = search::find(&m, &e.tracks[0]).await.ok();
    assert!(uri.is_some_and(|u| u.starts_with("src://yt/video/")));
}

/// Live proof (#832): the first resolution searches the sources, the copy
/// the user chose is then served from the local memory without any search,
/// and forgetting it makes the search happen again. Run with:
/// `cargo test -p auris-sources --lib live_chosen_copy -- --include-ignored`
#[tokio::test]
#[ignore = "network: open.spotify.com and archive.org"]
async fn live_chosen_copy_is_served_from_memory_without_searching_832() {
    // Rick Astley, "Never Gonna Give You Up": a copy is on archive.org.
    let uri = "spotify:track:13OKTzz014LoWpLLsP8AH5";
    let mut s = auris_core::Source::new_local("ar", "/tmp");
    s.id = "ar".into();
    s.kind = SourceKind::Archive;
    let (m, _store) = manager_with_store(vec![s]);

    // 1. first resolution: a real search (open.spotify.com + archive.org)
    let found = playable_uri(&m, uri).await.unwrap();
    assert!(found.starts_with("src://ar/file/"), "{found}");

    // 2. the user keeps that copy
    remember_choice(&m, uri, &found).unwrap();

    // 3. with the only search source disabled, a search could not succeed:
    //    the local memory is what answers now, with no search at all.
    let mut off = m.get("ar").unwrap();
    off.enabled = false;
    m.update(off).unwrap();
    let again = playable_uri(&m, uri).await.unwrap();
    assert_eq!(again, found, "the chosen copy must come from the memory");

    // 4. forgetting the choice makes the (now impossible) search happen again
    assert!(forget_choice(&m, uri).unwrap());
    let err = playable_uri(&m, uri).await.unwrap_err();
    assert!(
        err.to_string().contains("aucune source de recherche"),
        "{err}"
    );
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
                year: Some(1987),
                cover_url: Some("https://img/640".into()),
                ..want("Together Forever", &["Rick Astley", "Guest"], 205_500)
            },
            SpotifyTrack {
                uri: String::new(),
                ..want("No URI", &["X"], 0)
            },
        ],
        cover_url: None,
        artist: None,
        year: None,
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
    assert_eq!(t.year, Some(1987), "release year kept (#833)");
    assert_eq!(
        t.external_url.as_deref(),
        Some("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT")
    );
    assert_eq!(
        t.cover_url.as_deref(),
        Some("https://img/640"),
        "the cover read on open.spotify.com is kept (#870)"
    );
    let bare = spotify_track(&want("Bare", &[], 0));
    assert_eq!(
        (bare.artist.as_str(), bare.duration_secs),
        ("Artiste inconnu", None)
    );
    // unknown album stays empty rather than « Album inconnu » (#833)
    assert_eq!(bare.album, "");
    assert_eq!(bare.year, None);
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

#[tokio::test]
async fn a_copy_found_earlier_skips_the_lookup_666() {
    let m = SourcesManager::new(vec![]).unwrap();
    let key = "src://dz/track/1";
    m.spotify_cache
        .lock()
        .unwrap()
        .insert(key.into(), "src://yt/video/a".into());
    // the wanted track is never read: no network, no search
    let unread = async { panic!("read although the copy is known") };
    assert_eq!(
        found_copy(&m, key, unread).await.unwrap(),
        "src://yt/video/a"
    );
    // nothing known and no searchable source: the miss is the error
    let rick = async { Ok(want(RICK, &["Rick Astley"], 0)) };
    let err = found_copy(&m, "src://dz/track/2", rick).await.unwrap_err();
    assert!(
        err.to_string().contains("aucune source de recherche"),
        "{err}"
    );
}

/// In-memory stand-in for the library's `match_overrides` tree.
#[derive(Default)]
struct MemStore(std::sync::Mutex<std::collections::HashMap<String, String>>);

impl MatchOverrides for MemStore {
    fn get(&self, key: &str) -> Option<String> {
        self.0.lock().unwrap().get(key).cloned()
    }
    fn set(&self, key: &str, chosen: &str) -> Result<()> {
        self.0.lock().unwrap().insert(key.into(), chosen.into());
        Ok(())
    }
    fn remove(&self, key: &str) -> Result<bool> {
        Ok(self.0.lock().unwrap().remove(key).is_some())
    }
}

const ID: &str = "4cOdK2wGLETKBW3PvgPWqT";

fn manager_with_store(
    sources: Vec<auris_core::Source>,
) -> (SourcesManager, Arc<dyn MatchOverrides>) {
    let m = SourcesManager::new(sources).unwrap();
    let store: Arc<dyn MatchOverrides> = Arc::new(MemStore::default());
    m.set_match_overrides(&store);
    (m, store)
}

fn local(id: &str) -> auris_core::Source {
    let mut s = auris_core::Source::new_local(id, "/tmp");
    s.id = id.into();
    s
}

#[tokio::test]
async fn playable_uri_plays_the_chosen_copy_without_searching_832() {
    // no source and no network: only the memory can answer
    let (m, store) = manager_with_store(vec![]);
    store
        .set(&format!("spotify:track:{ID}"), "src://yt/video/chosen")
        .unwrap();
    // the search result of an earlier play does not win over the choice
    m.spotify_cache.lock().unwrap().insert(
        format!("spotify:track:{ID}"),
        "src://yt/video/searched".into(),
    );
    for uri in [
        format!("spotify:track:{ID}"),
        format!("https://open.spotify.com/track/{ID}?si=x"),
    ] {
        assert_eq!(
            playable_uri(&m, &uri).await.unwrap(),
            "src://yt/video/chosen",
            "{uri}"
        );
    }
}

#[test]
fn remember_checks_the_track_and_the_copy_832() {
    let (m, store) = manager_with_store(vec![local("yt")]);
    let key = format!("spotify:track:{ID}");
    assert!(matches!(
        remember_choice(&m, &format!("spotify:album:{ID}"), "src://yt/video/a"),
        Err(AurisError::InvalidUri(_))
    ));
    assert!(
        remember_choice(&m, &key, &key).is_err(),
        "a choice never points to another Spotify track"
    );
    assert!(matches!(
        remember_choice(&m, &key, "src://gone/video/a"),
        Err(AurisError::SourceNotFound(_))
    ));
    assert_eq!(store.get(&key), None, "nothing kept on a refusal");

    m.spotify_cache
        .lock()
        .unwrap()
        .insert(key.clone(), "src://yt/video/searched".into());
    remember_choice(
        &m,
        &format!("https://open.spotify.com/track/{ID}"),
        " src://yt/video/a ",
    )
    .unwrap();
    assert_eq!(store.get(&key).as_deref(), Some("src://yt/video/a"));
    assert!(
        m.spotify_cache.lock().unwrap().is_empty(),
        "the old search result is dropped"
    );
    remember_choice(&m, &key, "https://example.com/a.flac").unwrap();

    assert!(forget_choice(&m, &key).unwrap());
    assert!(!forget_choice(&m, &key).unwrap());
    assert_eq!(store.get(&key), None);
}

/// A file can be moved, or on a NAS that is off: the title still plays, and the
/// choice stays for the day the file is back.
#[tokio::test]
async fn a_chosen_file_that_is_missing_gives_way_to_a_search_1165() {
    let dir = std::env::temp_dir().join(format!("auris-choice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("found.flac"), b"found").unwrap();
    let mut music = auris_core::Source::new_local("music", dir.to_str().unwrap());
    music.id = "music".into();
    let (m, store) = manager_with_store(vec![music]);
    let key = format!("spotify:track:{ID}");
    // what a search would find
    let search = |uri: &str| {
        m.spotify_cache
            .lock()
            .unwrap()
            .insert(key.clone(), uri.into())
    };
    let read = async |chosen: &str| {
        store.set(&key, chosen).unwrap();
        let mut file = m.open_uri(&key).await?;
        let mut text = String::new();
        std::io::Read::read_to_string(&mut file, &mut text).unwrap();
        Ok::<_, AurisError>(text)
    };
    for chosen in ["src://music/gone.flac", "src://removed/gone.flac"] {
        search("src://music/found.flac");
        assert_eq!(read(chosen).await.unwrap(), "found", "{chosen}");
        assert_eq!(store.get(&key).as_deref(), Some(chosen));
    }
    // the file is back
    std::fs::write(dir.join("gone.flac"), b"chosen").unwrap();
    assert_eq!(read("src://music/gone.flac").await.unwrap(), "chosen");
    // the copy that was found is gone too: looked up again next time
    search("src://music/gone too.flac");
    assert!(read("src://removed/gone.flac").await.is_err());
    assert!(m.spotify_cache.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The chosen file is gone, and the copy found instead is on Deezer, which has
/// a search of its own: each search waits for its turn, no opening holds it.
#[tokio::test]
async fn a_missing_file_gives_way_to_a_copy_on_deezer_1165_1170() {
    use std::time::Duration;
    use tokio::time::timeout;

    let dir = std::env::temp_dir().join(format!("auris-join-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("full.flac"), b"full").unwrap();
    let mut music = auris_core::Source::new_local("music", dir.to_str().unwrap());
    music.id = "music".into();
    let mut deezer = local("dz");
    deezer.kind = SourceKind::Deezer;
    let (m, store) = manager_with_store(vec![music, deezer]);
    let key = format!("spotify:track:{ID}");
    store.set(&key, "src://music/gone.flac").unwrap();
    // what the searches would find
    let found = |of: &str, copy: &str| {
        let mut known = m.spotify_cache.lock().unwrap();
        known.insert(of.into(), copy.into());
    };
    found("src://dz/track/1", "src://music/full.flac");

    // the second search waits for its turn: another one starts after the first
    found(&key, "src://music/full.flac");
    let first = m.spotify_resolving.lock().await;
    let mut opening = std::pin::pin!(m.open_uri(&key));
    let mut other = std::pin::pin!(m.spotify_resolving.lock());
    let short = Duration::from_millis(50);
    assert!(timeout(short, &mut opening).await.is_err());
    assert!(timeout(short, &mut other).await.is_err());
    drop(first);
    let long = Duration::from_secs(1);
    let (running, early) = tokio::join!(other, timeout(long, &mut opening));
    assert!(early.is_err(), "searched during another search");
    drop(running);
    let opened = timeout(Duration::from_secs(5), opening).await;
    assert!(opened.expect("its turn never comes").is_ok());

    found(&key, "src://dz/track/1");
    let opened = timeout(Duration::from_secs(5), m.open_uri(&key)).await;
    let mut file = opened.expect("it waits for itself").unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut file, &mut text).unwrap();
    assert_eq!(text, "full");
    drop(file);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The link is played and remembered whole, but never logged whole.
#[tokio::test]
async fn the_chosen_link_is_logged_without_its_private_parts_1039() {
    let (m, store) = manager_with_store(vec![]);
    let key = format!("spotify:track:{ID}");
    let link = "http://bob:PASSMARK@h/a.flac?sig=SECRETMARK";
    let log = crate::test_log::TestLog::start();
    remember_choice(&m, &key, link).unwrap();
    assert_eq!(playable_uri(&m, &key).await.unwrap(), link);
    assert_eq!(store.get(&key).as_deref(), Some(link));
    let log = log.text();
    assert_eq!(log.matches("http://h/a.flac").count(), 2, "{log}");
    assert!(!log.contains("MARK"), "{log}");
}

#[test]
fn remember_needs_the_library_store_832() {
    let m = SourcesManager::new(vec![local("yt")]).unwrap();
    let key = format!("spotify:track:{ID}");
    assert!(remember_choice(&m, &key, "src://yt/video/a").is_err());
    assert!(forget_choice(&m, &key).is_err());
}

#[test]
fn stream_order_changes_the_source_searched_first_844() {
    let source = |id: &str, kind: &str| {
        let mut s = local(id);
        s.kind = serde_json::from_value(serde_json::json!({ "kind": kind })).unwrap();
        s
    };
    let m = SourcesManager::new(vec![source("yt", "youtube"), source("ia", "archive")]).unwrap();
    let ids = |m: &SourcesManager| -> Vec<String> {
        search::ranked_sources(m)
            .into_iter()
            .map(|s| s.id)
            .collect()
    };
    assert_eq!(ids(&m), ["ia", "yt"], "default: archive.org before YouTube");
    m.set_stream_order(vec!["youtube", "archive", "qobuz", "tidal"]);
    assert_eq!(ids(&m), ["yt", "ia"], "configured: YouTube first");
}
