//! Tests of the sources manager.

use super::*;

fn mgr_with(names: &[&str]) -> SourcesManager {
    let sources: Vec<Source> = names
        .iter()
        .map(|n| {
            let mut s = Source::new_local(n, "/tmp");
            s.id = n.to_string();
            s
        })
        .collect();
    SourcesManager::new(sources).unwrap()
}

#[test]
fn move_source_reordonne() {
    let m = mgr_with(&["a", "b", "c"]);
    m.move_source("c", -1).unwrap();
    let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids, vec!["a", "c", "b"]);
    m.move_source("a", -1).unwrap(); // already at the top: no-op
    let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids, vec!["a", "c", "b"]);
    m.move_source("a", 1).unwrap();
    let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids, vec!["c", "a", "b"]);
    m.move_source("b", 1).unwrap(); // already at the bottom: no-op
    let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids, vec!["c", "a", "b"]);
    assert!(m.move_source("zzz", 1).is_err());
}

#[test]
fn move_source_to_reordonne_464() {
    let m = mgr_with(&["a", "b", "c"]);
    // drag & drop (#464): "c" dropped at position 0
    m.move_source_to("c", 0).unwrap();
    let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids, vec!["c", "a", "b"]);
    m.move_source_to("c", 2).unwrap();
    let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids, vec!["a", "b", "c"]);
    m.move_source_to("a", 99).unwrap(); // clamped at the end
    let ids: Vec<String> = m.list().iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids, vec!["b", "c", "a"]);
    assert!(m.move_source_to("zzz", 0).is_err());
}

#[tokio::test]
async fn probe_source_inconnue_ou_desactivee() {
    let m = mgr_with(&["a"]);
    let h = m.probe("inconnue").await;
    assert!(!h.ok);
    assert_eq!(h.detail, "source inconnue");
    m.set_enabled("a", false).unwrap();
    let h = m.probe("a").await;
    assert!(!h.ok);
    assert_eq!(h.detail, "source désactivée");
    assert!(h.latency_ms.is_none());
}

#[tokio::test]
async fn browse_cache_remote_hit_then_invalidated_on_remove() {
    let mut s = Source::new_local("dz", "/tmp");
    s.id = "dz".into();
    s.kind = SourceKind::Deezer;
    let m = SourcesManager::new(vec![s]).unwrap();
    let uri = "src://dz";
    let entry = BrowseEntry {
        name: "x".into(),
        uri: "src://dz/track/1".into(),
        is_dir: false,
        size: None,
        format: None,
        is_audio: true,
        meta: None,
    };
    // seed the cache: browse must return it without any network call
    m.browse_cache.lock().unwrap().insert(
        uri.to_string(),
        (std::time::Instant::now(), vec![entry.clone()]),
    );
    let got = m.browse(uri).await.unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].name, "x");
    // removing the source drops its cached listings
    m.remove("dz").unwrap();
    assert!(m.browse_cache.lock().unwrap().get(uri).is_none());
}

#[tokio::test]
async fn browse_cache_ignores_local_sources() {
    let m = mgr_with(&["a"]);
    let _ = m.browse("src://a").await.unwrap();
    assert!(m.browse_cache.lock().unwrap().is_empty());
}

#[test]
fn archive_preroll_requires_an_enabled_disk_cache() {
    let source = Source {
        id: "archive".into(),
        name: "Internet Archive".into(),
        kind: SourceKind::Archive,
        enabled: true,
    };
    let root = std::env::temp_dir().join(format!("auris-source-cache-{}", uuid::Uuid::new_v4()));
    let sources = SourcesManager::with_data_dir(vec![source], Some(root)).unwrap();

    assert!(sources.should_preroll("src://archive/file/item/track.mp3"));
    assert!(!sources.should_preroll("https://archive.org/download/item/track.mp3"));
    sources.set_stream_cache_enabled(false);
    assert!(!sources.should_preroll("src://archive/file/item/track.mp3"));
}

#[test]
fn stream_cache_settings_info_and_clear_go_through_the_disk_cache() {
    let root = std::env::temp_dir().join(format!("auris-source-cache-{}", uuid::Uuid::new_v4()));
    let sources = SourcesManager::with_data_dir(vec![], Some(root.clone())).unwrap();
    assert!(sources.stream_cache_enabled());
    sources.set_stream_cache_enabled(false);
    assert!(!sources.stream_cache_enabled());
    sources.set_stream_cache_enabled(true);

    let cache_dir = root.join("cache").join("streams");
    std::fs::create_dir_all(&cache_dir).unwrap();
    std::fs::write(cache_dir.join("a.audio"), [0u8; 3]).unwrap();
    std::fs::write(cache_dir.join("b.audio"), [0u8; 4]).unwrap();
    std::fs::write(cache_dir.join("a.complete"), "3").unwrap();
    assert_eq!(
        sources.stream_cache_info().unwrap(),
        (7, 2, 2 * 1024 * 1024 * 1024)
    );

    sources.clear_stream_cache().unwrap();
    assert_eq!(
        sources.stream_cache_info().unwrap(),
        (0, 0, 2 * 1024 * 1024 * 1024)
    );
    assert!(!cache_dir.join("a.complete").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn block_on_drives_a_future_that_wakes_itself() {
    struct YieldOnce(bool);
    impl std::future::Future for YieldOnce {
        type Output = u8;
        fn poll(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<u8> {
            if self.0 {
                return std::task::Poll::Ready(42);
            }
            self.0 = true;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    }
    assert_eq!(block_on(YieldOnce(false)), 42);
}

#[test]
fn stream_cache_is_disabled_without_a_data_dir() {
    let sources = SourcesManager::new(vec![]).unwrap();
    assert!(!sources.stream_cache_enabled());
    assert_eq!(
        sources.stream_cache_info().unwrap(),
        (0, 0, 2 * 1024 * 1024 * 1024)
    );
}

fn spotify_source(id: &str) -> Source {
    Source {
        id: id.into(),
        name: "Spotify Connect".into(),
        kind: SourceKind::Spotify {
            device_name: String::new(),
            username: "user".into(),
            password: String::new(),
            credentials_path: String::new(),
            bitrate: 320,
            backend: String::new(),
            alsa_device: "default".into(),
            cache_dir: String::new(),
        },
        enabled: true,
    }
}

#[test]
fn seconde_source_spotify_refusee_737() {
    let m = SourcesManager::new(vec![]).unwrap();
    m.add(spotify_source("sp1")).unwrap();
    // A second Spotify Connect source is refused, whatever its id: the hub
    // starts the first enabled one, so two cards would share one configuration.
    let err = m.add(spotify_source("sp2")).err().unwrap().to_string();
    assert!(err.contains("Spotify Connect"), "unexpected error: {err}");
    assert_eq!(m.list().len(), 1);
    // Updating the existing source still works (remove + add).
    let mut updated = spotify_source("sp1");
    updated.name = "Salon".into();
    m.update(updated).unwrap();
    assert_eq!(m.list()[0].name, "Salon");
    // A rejected edit does not drop the existing source: update validates
    // the new definition before removing the old one (#737).
    let mut invalid = spotify_source("sp1");
    let SourceKind::Spotify { bitrate, .. } = &mut invalid.kind else {
        unreachable!()
    };
    *bitrate = 128;
    assert!(m.update(invalid).is_err());
    assert_eq!(m.list().len(), 1, "rejected edit must keep the source");
    assert_eq!(m.list()[0].name, "Salon");
    // Other kinds are unaffected.
    let mut radio = Source::new_radio("R", "http://x");
    radio.id = "r1".into();
    m.add(radio).unwrap();
    assert_eq!(m.list().len(), 2);
}

/// In-memory stand-in for the library's `match_overrides` tree.
#[derive(Default)]
struct MemStore(
    std::sync::Mutex<HashMap<String, String>>,
    /// Number of reads.
    std::sync::atomic::AtomicUsize,
);

impl MatchOverrides for MemStore {
    fn get(&self, key: &str) -> Option<String> {
        self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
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

#[test]
fn resolved_copy_lit_la_memoire_des_correspondances_833() {
    let m = mgr_with(&["yt"]);
    let uri = "spotify:track:4cOdK2wGLETKBW3PvgPWqT";
    let key = "spotify:track:4cOdK2wGLETKBW3PvgPWqT".to_string();

    // nothing known: None
    assert!(m.resolved_copy(uri).is_none());
    // not a Spotify track URI: None
    assert!(m.resolved_copy("src://yt/video/x").is_none());
    assert!(m.resolved_copy("https://example.com/x.mp3").is_none());

    // found by the automatic search (process cache)
    m.spotify_cache
        .lock()
        .unwrap()
        .insert(key.clone(), "src://yt/video/abc".into());
    let r = m.resolved_copy(uri).unwrap();
    assert_eq!(r.uri, "src://yt/video/abc");
    assert_eq!(r.source_id, "yt");
    assert_eq!(r.source_name, "yt");
    assert_eq!(r.origin, ResolvedOrigin::Search);

    // the user's chosen copy wins over the search cache
    let store: Arc<dyn MatchOverrides> = Arc::new(MemStore::default());
    m.set_match_overrides(&store);
    store.set(&key, "src://yt/video/chosen").unwrap();
    let r = m.resolved_copy(uri).unwrap();
    assert_eq!(r.uri, "src://yt/video/chosen");
    assert_eq!(r.origin, ResolvedOrigin::Chosen);

    // a direct http copy names the HTTP pseudo-source
    store.set(&key, "https://cdn.example.com/x.mp3").unwrap();
    let r = m.resolved_copy(uri).unwrap();
    assert_eq!(r.source_id, "http");
    assert_eq!(r.origin, ResolvedOrigin::Chosen);

    // an open.spotify.com link resolves to the same key
    let r = m
        .resolved_copy("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT")
        .unwrap();
    assert_eq!(r.uri, "https://cdn.example.com/x.mp3");

    // a Deezer track played from its full copy names it too (#666)
    m.add(deezer_source("dz")).unwrap();
    m.spotify_cache
        .lock()
        .unwrap()
        .insert("src://dz/track/1".into(), "src://yt/video/full".into());
    let r = m.resolved_copy("src://dz/track/1").unwrap();
    assert_eq!(r.uri, "src://yt/video/full");
    assert_eq!(r.origin, ResolvedOrigin::Search);
    // no copy known for that one
    assert!(m.resolved_copy("src://dz/track/2").is_none());
}

fn deezer_source(id: &str) -> Source {
    Source {
        id: id.into(),
        name: "Deezer".into(),
        kind: SourceKind::Deezer,
        enabled: true,
    }
}

#[test]
fn resolved_copy_reads_the_choices_only_for_a_track_with_copies_1217() {
    let m = mgr_with(&["yt"]);
    m.add(deezer_source("dz")).unwrap();
    let store = Arc::new(MemStore::default());
    let choices: Arc<dyn MatchOverrides> = store.clone();
    m.set_match_overrides(&choices);
    let reads = || store.1.load(std::sync::atomic::Ordering::SeqCst);

    for uri in [
        "src://yt/video/x",
        "src://yt/track/1",
        "src://dz/album/1",
        "src://gone/track/1",
        "https://example.com/x.mp3",
    ] {
        assert!(m.resolved_copy(uri).is_none(), "{uri}");
    }
    assert_eq!(reads(), 0);

    assert!(m.resolved_copy("src://dz/track/1").is_none());
    assert_eq!(reads(), 1);
}

#[test]
fn manager_still_answers_after_a_panic_in_a_lock_holder_615() {
    let m = mgr_with(&["a", "b"]);
    std::thread::scope(|s| {
        let holder = s.spawn(|| {
            let _sources = m.sources.write().unwrap();
            let _backends = m.backends.write().unwrap();
            let _overrides = m.match_overrides.write().unwrap();
            let _browse = m.browse_cache.lock().unwrap();
            let _spotify = m.spotify_cache.lock().unwrap();
            panic!("simulated poison");
        });
        assert!(holder.join().is_err());
    });
    assert!(m.sources.is_poisoned() && m.backends.is_poisoned());

    assert_eq!(m.list().len(), 2);
    assert!(m.get("a").is_some());
    // a valid id: an invalid one is answered before any lock is taken
    assert!(
        m.resolved_copy("spotify:track:4cOdK2wGLETKBW3PvgPWqT")
            .is_none()
    );
    m.set_enabled("a", false).unwrap();
    m.remove("b").unwrap();
    assert_eq!(m.list().len(), 1);
}

#[test]
fn replace_all_follows_the_new_list_and_keeps_unchanged_backends_896() {
    let mgr = mgr_with(&["a", "b", "c"]);
    let [a, b, c] = mgr.list().try_into().expect("three sources");
    let kept = mgr.backend(&c.id).unwrap();

    let mut renamed = a.clone();
    renamed.name = "renamed".into();
    let added = Source::new_local("d", "/tmp");
    let new = vec![c.clone(), renamed.clone(), added.clone()];
    let mut touched = mgr.replace_all(new.clone()).unwrap();
    touched.sort();

    let mut expected = vec![a.id.clone(), b.id.clone(), added.id.clone()];
    expected.sort();
    assert_eq!(touched, expected);
    assert_eq!(mgr.list(), new);
    assert!(mgr.backend(&b.id).is_none());
    assert!(mgr.backend(&added.id).is_some());
    assert_eq!(mgr.backend(&a.id).unwrap().source().name, "renamed");
    assert!(Arc::ptr_eq(&kept, &mgr.backend(&c.id).unwrap()));
    // the same list again changes nothing
    assert!(mgr.replace_all(new).unwrap().is_empty());
}

#[test]
fn replace_all_changes_nothing_when_a_source_is_rejected_896() {
    let mgr = mgr_with(&["a"]);
    let before = mgr.list();
    let spotify = |id: &str| Source {
        id: id.into(),
        name: id.into(),
        kind: SourceKind::Spotify {
            device_name: String::new(),
            username: "u".into(),
            password: "p".into(),
            credentials_path: String::new(),
            bitrate: 320,
            backend: String::new(),
            alsa_device: "default".into(),
            cache_dir: String::new(),
        },
        enabled: true,
    };
    // only one Spotify Connect source is supported (#737)
    assert!(mgr.replace_all(vec![spotify("s1"), spotify("s2")]).is_err());
    let missing = Source::new_local("missing", "/no/such/folder/896");
    assert!(mgr.replace_all(vec![spotify("s1"), missing]).is_err());
    assert_eq!(mgr.list(), before);
    assert!(mgr.backend("s1").is_none());
    assert!(mgr.backend(&before[0].id).is_some());
}
