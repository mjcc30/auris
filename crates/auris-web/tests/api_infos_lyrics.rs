//! Integration tests: "now playing" panel (Cover / Infos / Lyrics).
//! - GET /api/lyrics/{track_id}: lrclib.net fallback (injected HTTP fetcher) with
//!   synced LRC lyrics parsed into [[secs, line], ...].
//! - GET /api/infos/{track_id}: Wikipedia bio (injected fetcher) cached
//!   in sled (2nd call -> source "cache", no new HTTP call).
//! - unknown id -> 400 {"error": ...}.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use auris_core::Source;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

fn write_test_wav(path: &std::path::Path, secs: u32) {
    let rate = 44100u32;
    let frames = rate * secs;
    let data_len = frames * 2 * 2;
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data_len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let v =
            ((i as f32 * 440.0 * 2.0 * std::f32::consts::PI / rate as f32).sin() * 8000.0) as i16;
        w.extend_from_slice(&v.to_le_bytes());
        w.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, w).unwrap();
}

/// Fake HTTP fetcher: lrclib returns LRC lyrics, Wikipedia a bio.
/// `wiki_calls` counts Wikipedia calls (to check the sled cache).
fn fake_http(wiki_calls: Arc<AtomicUsize>) -> auris_web::ExtHttpGet {
    Arc::new(move |url: &str| {
        // like the real lrclib: `duration` must be between 1 and 3600
        if url.contains("lrclib.net/api/get") && !url.ends_with("&duration=0") {
            return Ok(HIT.to_string());
        }
        if url.contains("lrclib.net/api/search") {
            return Ok("[]".to_string());
        }
        if url.contains("wikipedia.org") {
            wiki_calls.fetch_add(1, Ordering::Relaxed);
            return Ok(r#"{"extract":"Bio test de l'artiste."}"#.to_string());
        }
        Err(Some(404))
    })
}

const HIT: &str =
    r#"{"syncedLyrics":"[00:01.00]Hello\n[00:05.50]World","plainLyrics":"Hello\nWorld"}"#;

async fn spawn_server() -> (String, String, Arc<AtomicUsize>) {
    let wiki_calls = Arc::new(AtomicUsize::new(0));
    let (base, src_id) = spawn_with(fake_http(wiki_calls.clone())).await;
    (base, src_id, wiki_calls)
}

async fn spawn_with(fetch: auris_web::ExtHttpGet) -> (String, String) {
    let root = unique_tmp("np");
    let dir = root.join("music/1970/Test");
    std::fs::create_dir_all(&dir).unwrap();
    write_test_wav(&dir.join("01 Test.wav"), 1);

    let src = Source::new_local("local1", root.join("music").to_str().unwrap());
    let sources = Arc::new(SourcesManager::new(vec![src.clone()]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let mut state = AppState::new(engine, library, sources, updater, root.clone());
    state.ext_http = Some(fetch);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), src.id)
}

async fn get_json(url: &str) -> serde_json::Value {
    let r = reqwest::get(url).await.unwrap();
    r.error_for_status().unwrap().json().await.unwrap()
}

/// #847: an lrclib that fails or refuses says nothing about the lyrics.
#[tokio::test]
async fn an_lrclib_that_fails_is_unavailable_not_none_847() {
    type Answer = Result<&'static str, Option<u16>>;
    // what `/api/get` answers, what `/api/search` answers, the source told
    let cases: [(Answer, Answer, &str); 7] = [
        (Err(Some(429)), Err(Some(429)), "unavailable"),
        (Err(Some(404)), Err(Some(503)), "unavailable"),
        // no answer at all, then a search that finds nothing
        (Err(None), Ok("[]"), "unavailable"),
        (Err(Some(403)), Ok("[]"), "unavailable"),
        (Err(Some(404)), Ok("[]"), "none"),
        (Err(Some(400)), Err(Some(400)), "none"),
        (Err(Some(429)), Ok(r#"[{"plainLyrics":"Hello"}]"#), "lrclib"),
    ];
    for (get, search, source) in cases {
        let (base, _) = spawn_with(Arc::new(move |url: &str| {
            let answer = if url.contains("/api/get") {
                get
            } else {
                search
            };
            answer.map(str::to_string)
        }))
        .await;
        let l = get_json(&format!("{base}/api/lyrics/lookup?artist=a&title=b")).await;
        assert_eq!(l["source"], source, "{get:?} {search:?}");
        if source != "lrclib" {
            assert_eq!(l["plain"], serde_json::Value::Null);
            assert_eq!(l["synced"], serde_json::json!([]));
        }
    }
}

/// A refusal is logged, without the query of the address: a key may be there.
#[tokio::test]
async fn a_429_or_a_5xx_is_logged_without_the_query_847() {
    let path = unique_tmp("log");
    let file = std::fs::File::create(&path).unwrap();
    // the only test of this binary that reads the log: it sets it up
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(Arc::new(file))
        .init();
    let (base, _) = spawn_with(Arc::new(|url: &str| {
        Err(Some(if url.contains("/api/get") { 429 } else { 503 }))
    }))
    .await;
    get_json(&format!("{base}/api/lyrics/lookup?artist=SECRET&title=b")).await;
    let log = std::fs::read_to_string(&path).unwrap();
    for part in [
        "WARN",
        "GET https://lrclib.net/api/get answered 429",
        "GET https://lrclib.net/api/search answered 503",
    ] {
        assert!(log.contains(part), "{part} not in: {log}");
    }
    assert!(!log.contains("SECRET"), "{log}");
}

/// The failure is not remembered: the next request asks lrclib again.
#[tokio::test]
async fn lyrics_refused_once_are_asked_again_847() {
    let refusing = Arc::new(AtomicBool::new(true));
    let switch = refusing.clone();
    let (base, src_id) = spawn_with(Arc::new(move |_: &str| {
        if switch.load(Ordering::Relaxed) {
            Err(Some(429))
        } else {
            Ok(HIT.to_string())
        }
    }))
    .await;
    let http = reqwest::Client::new();
    wait_scan_done(&http, &base, &src_id).await;
    let track = first_track(&http, &base).await;
    let url = format!("{base}/api/lyrics/{}", track["id"].as_str().unwrap());
    // the web page keeps the last answer of a route for offline use, unless
    // it says `no-store`: a failure must not replace the lyrics kept there
    let refused = reqwest::get(&url).await.unwrap();
    assert_eq!(refused.headers()["cache-control"], "no-store");
    let l: serde_json::Value = refused.json().await.unwrap();
    assert_eq!(l["source"], "unavailable");
    refusing.store(false, Ordering::Relaxed);
    let found = reqwest::get(&url).await.unwrap();
    assert_eq!(found.headers().get("cache-control"), None);
    let l: serde_json::Value = found.json().await.unwrap();
    assert_eq!(l["source"], "lrclib");
}

async fn wait_scan_done(http: &reqwest::Client, base: &str, source_id: &str) {
    http.post(format!("{base}/api/library/scan"))
        .json(&serde_json::json!({"source_id": source_id}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let mut last = serde_json::Value::Null;
    for _ in 0..2400 {
        let st: serde_json::Value = http
            .get(format!("{base}/api/library/scan/status"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if st["running"] == false {
            return;
        }
        last = st;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("scan jamais termine apres 120s, dernier statut: {last}");
}

async fn first_track(http: &reqwest::Client, base: &str) -> serde_json::Value {
    let tracks: Vec<serde_json::Value> = http
        .get(format!("{base}/api/library/tracks"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tracks.len(), 1);
    tracks.into_iter().next().unwrap()
}

#[tokio::test]
async fn paroles_via_lrclib_avec_lrc_synchronise() {
    let (base, src_id, _wiki) = spawn_server().await;
    let http = reqwest::Client::new();
    wait_scan_done(&http, &base, &src_id).await;
    let track = first_track(&http, &base).await;
    let id = track["id"].as_str().unwrap().to_string();

    // the test WAV has no USLT tag -> lrclib.net fallback
    let l: serde_json::Value = http
        .get(format!("{base}/api/lyrics/{id}"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(l["source"], "lrclib");
    assert_eq!(l["plain"], "Hello\nWorld");
    let synced = l["synced"].as_array().unwrap();
    assert_eq!(synced.len(), 2);
    assert_eq!(synced[0][0].as_f64().unwrap(), 1.0);
    assert_eq!(synced[0][1], "Hello");
    assert_eq!(synced[1][0].as_f64().unwrap(), 5.5);
    assert_eq!(synced[1][1], "World");

    // unknown id -> 400 {"error": ...}
    let resp = http
        .get(format!(
            "{base}/api/lyrics/00000000-0000-0000-0000-000000000000"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert!(body["error"].as_str().unwrap().contains("introuvable"));
}

#[tokio::test]
async fn infos_avec_bio_wikipedia_cachee_dans_sled() {
    let (base, src_id, wiki_calls) = spawn_server().await;
    let http = reqwest::Client::new();
    wait_scan_done(&http, &base, &src_id).await;
    let track = first_track(&http, &base).await;
    let id = track["id"].as_str().unwrap().to_string();

    let i: serde_json::Value = http
        .get(format!("{base}/api/infos/{id}"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(i["title"], "01 Test.wav");
    assert_eq!(i["bio"], "Bio test de l'artiste.");
    assert_eq!(i["bio_source"], "wikipedia");
    // WAV without tags: fallback album "Album inconnu" (scan only reads tags)
    assert_eq!(i["album_info"]["title"], "Album inconnu");
    let calls_after_first = wiki_calls.load(Ordering::Relaxed);
    assert!(calls_after_first >= 1, "Wikipedia a du être appelé");

    // 2nd call: bio served from the sled cache, no additional HTTP call
    let i2: serde_json::Value = http
        .get(format!("{base}/api/infos/{id}"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(i2["bio"], "Bio test de l'artiste.");
    assert_eq!(i2["bio_source"], "cache");
    assert_eq!(
        wiki_calls.load(Ordering::Relaxed),
        calls_after_first,
        "le cache sled doit éviter un nouvel appel Wikipedia"
    );

    // unknown id -> 400
    let resp = http
        .get(format!(
            "{base}/api/infos/00000000-0000-0000-0000-000000000000"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}

/// #833: a track played from a direct URL is deliberately NOT recorded in
/// the library (#777), yet /api/infos and /api/lyrics must answer from the
/// engine state (current track or queue, same id) — without probing the
/// stream (port 9 is closed: a probe would fail the request), without
/// Wikipedia or lrclib, and without any library write.
#[tokio::test]
async fn infos_et_paroles_d_une_piste_hors_bibliotheque_833() {
    let (base, src_id, wiki_calls) = spawn_server().await;
    let http = reqwest::Client::new();
    wait_scan_done(&http, &base, &src_id).await;

    // Queue a direct URL: not a file, so never recorded (#777). The engine
    // only publishes the queue event (no playback), so nothing is opened.
    let st: serde_json::Value = http
        .post(format!("{base}/api/queue/add"))
        .json(&serde_json::json!({
            "uri": "http://127.0.0.1:9/morceau-distant.mp3",
            "title": "Morceau distant"
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let id = st["queue"][0]["id"].as_str().unwrap().to_string();
    assert!(!id.is_empty());

    // infos: 200 from the engine fallback, track fields only.
    let i: serde_json::Value = http
        .get(format!("{base}/api/infos/{id}"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(i["track_id"], id);
    assert_eq!(i["title"], "Morceau distant");
    assert_eq!(i["bio"], serde_json::Value::Null);
    assert_eq!(i["bio_source"], "none");
    assert_eq!(i["musicbrainz"], serde_json::Value::Null);
    assert_eq!(
        wiki_calls.load(Ordering::Relaxed),
        0,
        "pas de Wikipedia pour une piste hors bibliothèque"
    );

    // lyrics: 200, empty — no tag probe (the stream is never opened),
    // no lrclib either (the injected fetcher would have answered).
    let l: serde_json::Value = http
        .get(format!("{base}/api/lyrics/{id}"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(l["track_id"], id);
    assert_eq!(l["source"], "none");
    assert_eq!(l["plain"], serde_json::Value::Null);
    assert_eq!(l["synced"], serde_json::json!([]));

    // no library write: the scanned WAV is still the only library track.
    let tracks: Vec<serde_json::Value> = http
        .get(format!("{base}/api/library/tracks"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tracks.len(), 1);
}

#[tokio::test]
async fn lyrics_lookup_by_artist_and_title_672() {
    let (base, _src_id, _wiki) = spawn_server().await;
    let http = reqwest::Client::new();
    let l: serde_json::Value = http
        .get(format!("{base}/api/lyrics/lookup"))
        .query(&[("artist", "Daft Punk"), ("title", "One More Time")])
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(l["source"], "lrclib");
    assert_eq!(l["plain"], "Hello\nWorld");
    assert_eq!(l["synced"].as_array().unwrap().len(), 2);

    // a blank artist or title never reaches lrclib: empty answer, not an error
    let l: serde_json::Value = http
        .get(format!("{base}/api/lyrics/lookup"))
        .query(&[("artist", " "), ("title", "x")])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(l["source"], "none");
    assert!(l["synced"].as_array().unwrap().is_empty());
}
