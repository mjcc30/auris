//! Artist radio (#1132): the genre comes from the library first, MusicBrainz is
//! only a fallback. The directory is faked through `ext_http` and MusicBrainz
//! by a mini server on 127.0.0.1: no test calls the internet.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use auris_core::{MusicBrainzSettings, Source, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

/// One scripted answer of the fake MusicBrainz.
#[derive(Clone, Copy)]
enum Mb {
    /// 503 with this `Retry-After`.
    Busy(u64),
    /// The artist, with these tags.
    Tags(&'static [&'static str]),
}

struct FakeMb {
    url: String,
    /// Arrival time of each request.
    calls: Arc<Mutex<Vec<Instant>>>,
}

impl FakeMb {
    fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

/// Answers from `script` in order, then repeats its last answer.
async fn fake_mb(script: &[Mb]) -> FakeMb {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    let calls: Arc<Mutex<Vec<Instant>>> = Arc::default();
    let script = Arc::new(Mutex::new(VecDeque::from(script.to_vec())));
    let seen = calls.clone();
    let app = axum::Router::new().route(
        "/artist/",
        axum::routing::get(move || {
            seen.lock().unwrap().push(Instant::now());
            let answer = {
                let mut s = script.lock().unwrap();
                if s.len() > 1 {
                    s.pop_front()
                } else {
                    s.front().copied()
                }
            };
            async move {
                match answer {
                    Some(Mb::Busy(after)) => (
                        StatusCode::SERVICE_UNAVAILABLE,
                        [(header::RETRY_AFTER, after.to_string())],
                        axum::Json(json!({"error": "The MusicBrainz web server is busy"})),
                    )
                        .into_response(),
                    Some(Mb::Tags(tags)) => {
                        let tags: Vec<Value> = tags
                            .iter()
                            .enumerate()
                            .map(|(i, t)| json!({"name": t, "count": 10 - i as i64}))
                            .collect();
                        axum::Json(
                            json!({"artists": [{"id": "a1", "name": "Someone", "tags": tags}]}),
                        )
                        .into_response()
                    }
                    None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    FakeMb { url, calls }
}

/// The genre asked by a directory address.
fn genre_of(url: &str) -> String {
    url.split("/bytagexact/")
        .nth(1)
        .and_then(|rest| rest.split('?').next())
        .unwrap_or_default()
        .replace("%20", " ")
        .replace("%26", "&")
        .replace("%2C", ",")
        .replace("%2F", "/")
        .replace("%7C", "|")
}

/// Directory answer for one genre: "rare" has too few stations, an unknown
/// genre none, as the real directory does for `rap/hip hop` or `r&b`.
fn stations(genre: &str) -> String {
    let n = match genre {
        "alternative" | "hip hop" | "metal" | "pop" | "punk" | "rap" | "rnb" | "rock" => 3,
        "rare" => 2,
        _ => 0,
    };
    let list: Vec<Value> = (0..n)
        .map(|i| {
            json!({
                "stationuuid": format!("{genre}-{i}"),
                "name": format!("{genre} {i}"),
                "url": format!("http://127.0.0.1:9/{genre}-{i}.mp3"),
            })
        })
        .collect();
    Value::Array(list).to_string()
}

struct Server {
    base: String,
    root: std::path::PathBuf,
    state: AppState,
    /// Genres asked to the directory, in order.
    asked: Arc<Mutex<Vec<String>>>,
}

impl Server {
    /// The genres asked to the directory since the last call.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// `tracks`: (artist, album artist, genre). `directory_up` false: the radio
/// directory answers nothing. It never answers for the genre "broken".
async fn server(tracks: &[(&str, &str, Option<&str>)], mb: &FakeMb, directory_up: bool) -> Server {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("auris-artist-radio-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("music")).unwrap();
    let src = Source::new_local("local1", root.join("music").to_str().unwrap());
    let src_id = src.id.clone();
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    for (i, (artist, album_artist, genre)) in tracks.iter().enumerate() {
        let mut t = Track::new(format!("src://{src_id}/{i}.flac"), src_id.clone());
        t.title = format!("title {i}");
        t.album = "album".into();
        t.artist = artist.to_string();
        t.album_artist = album_artist.to_string();
        t.genre = genre.map(str::to_string);
        t.finalize_keys();
        library.upsert_track(&t).unwrap();
    }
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
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = asked.clone();
    state.ext_http = Some(Arc::new(move |url: &str| {
        let genre = genre_of(url);
        seen.lock().unwrap().push(genre.clone());
        if directory_up && genre != "broken" {
            Ok(stations(&genre))
        } else {
            Err(None)
        }
    }));
    state.settings.write().unwrap().musicbrainz = MusicBrainzSettings {
        enabled: true,
        api_url: Some(mb.url.clone()),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn({
        let st = state.clone();
        async move {
            axum::serve(listener, router(st)).await.unwrap();
        }
    });
    Server {
        base,
        root,
        state,
        asked,
    }
}

/// `GET /api/radios/artist`: (status, body).
async fn radio(s: &Server, name: &str) -> (u16, Value) {
    let r = reqwest::Client::new()
        .get(format!("{}/api/radios/artist", s.base))
        .query(&[("name", name)])
        .send()
        .await
        .unwrap();
    (r.status().as_u16(), r.json().await.unwrap())
}

/// The message of a refusal: one sentence for the person, nothing technical.
fn plain_message((status, body): (u16, Value)) -> String {
    assert_eq!(status, 400, "{body}");
    let msg = body["error"].as_str().unwrap().to_string();
    for technical in ["autre:", "http", "503", "127.0.0.1", "/", "?", "\n"] {
        assert!(!msg.contains(technical), "{technical:?} in {msg:?}");
    }
    msg
}

#[tokio::test]
async fn a_genre_of_the_library_needs_no_musicbrainz_1132() {
    let mb = fake_mb(&[Mb::Busy(1)]).await;
    let s = server(
        &[
            ("Green Day", "Green Day", Some("Punk Rock; Alternative")),
            ("Green Day", "Green Day", Some("ALTERNATIVE")),
            ("AC/DC", "AC/DC", Some("Metal")),
            ("Adele feat. X", "Adele", Some("Pop")),
        ],
        &mb,
        true,
    )
    .await;
    for (name, tag) in [
        ("Green Day", "alternative"),
        ("ac/dc", "metal"),
        ("Adele", "pop"),
    ] {
        let (status, body) = radio(&s, name).await;
        assert_eq!(status, 200, "{name}: {body}");
        assert_eq!(body["artist"], name);
        assert_eq!(body["tag"], tag);
        assert_eq!(body["stations"].as_array().unwrap().len(), 3);
    }
    assert_eq!(mb.count(), 0);
}

#[tokio::test]
async fn the_next_genre_is_tried_when_one_has_too_few_stations_1132() {
    let mb = fake_mb(&[Mb::Busy(1)]).await;
    let s = server(
        &[
            ("Band", "Band", Some("Rare")),
            ("Band", "Band", Some("Rare")),
            ("Band", "Band", Some("Rock")),
        ],
        &mb,
        true,
    )
    .await;
    let (status, body) = radio(&s, "Band").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["tag"], "rock");
    assert_eq!(mb.count(), 0);
}

#[tokio::test]
async fn post_starts_the_radio_of_the_library_genre_1132() {
    let mb = fake_mb(&[Mb::Busy(1)]).await;
    let s = server(&[("Band", "Band", Some("Rock"))], &mb, true).await;
    let r: Value = reqwest::Client::new()
        .post(format!("{}/api/radios/artist-radio", s.base))
        .json(&json!({"name": " Band "}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["artist"], "Band", "{r}");
    assert_eq!(r["tag"], "rock");
    assert_eq!(r["count"], 3);
    assert!(r["state"]["status"].is_string(), "{r}");
    // the engine takes the queue after the answer is made
    let start = Instant::now();
    while s.state.engine.state().queue.len() != 3 {
        assert!(start.elapsed() < Duration::from_secs(5), "no radio queued");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(mb.count(), 0);
}

#[tokio::test]
async fn musicbrainz_is_asked_again_after_a_503_and_its_genre_is_kept_1132() {
    let mb = fake_mb(&[Mb::Busy(2), Mb::Tags(&["rare", "Punk"])]).await;
    let s = server(&[("Band", "Band", None)], &mb, true).await;
    let (status, body) = radio(&s, "Band").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["tag"], "punk");
    assert_eq!(mb.count(), 2);
    let waited = {
        let calls = mb.calls.lock().unwrap();
        calls[1] - calls[0]
    };
    assert!(waited >= Duration::from_millis(1900), "{waited:?}");

    let (status, body) = radio(&s, "BAND").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["tag"], "punk");
    assert_eq!(mb.count(), 2, "the genre was not kept");
}

#[tokio::test]
async fn a_busy_musicbrainz_gives_a_plain_sentence_and_nothing_is_kept_1132() {
    // a long Retry-After is not obeyed: the person waits for the button
    let mb = fake_mb(&[Mb::Busy(120), Mb::Busy(1), Mb::Tags(&["punk"])]).await;
    let s = server(&[("Band", "Band", None)], &mb, true).await;
    let start = Instant::now();
    let msg = plain_message(radio(&s, "Band").await);
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(msg.contains("MusicBrainz"), "{msg}");
    assert_eq!(mb.count(), 2);

    let (status, body) = radio(&s, "Band").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(mb.count(), 3);
}

#[tokio::test]
async fn musicbrainz_switched_off_is_not_asked_1132() {
    let mb = fake_mb(&[Mb::Tags(&["punk"])]).await;
    let s = server(&[("Band", "Band", None)], &mb, true).await;
    s.state.settings.write().unwrap().musicbrainz.enabled = false;
    plain_message(radio(&s, "Band").await);
    assert_eq!(mb.count(), 0);
}

#[tokio::test]
async fn a_directory_down_is_not_an_artist_without_a_genre_1132() {
    let mb = fake_mb(&[Mb::Tags(&["none"])]).await;
    let up = server(&[("Band", "Band", None)], &mb, true).await;
    let without_genre = plain_message(radio(&up, "Band").await);
    let down = server(&[("Band", "Band", Some("Rock"))], &mb, false).await;
    let directory_down = plain_message(radio(&down, "Band").await);
    assert_ne!(without_genre, directory_down);
}

/// One artist whose only genre tag is `genre`, and a MusicBrainz that is busy.
async fn artist_with(genre: &str, directory_up: bool) -> (Server, FakeMb) {
    let mb = fake_mb(&[Mb::Busy(1)]).await;
    let s = server(&[("Band", "Band", Some(genre))], &mb, directory_up).await;
    (s, mb)
}

/// The radio of a genre tag: the genres asked to the directory, the last one
/// gives the radio, without MusicBrainz.
async fn assert_asked(genre: &str, asked: &[&str]) {
    let (s, mb) = artist_with(genre, true).await;
    let (status, body) = radio(&s, "Band").await;
    assert_eq!(status, 200, "{genre}: {body}");
    assert_eq!(body["tag"], *asked.last().unwrap(), "{genre}");
    assert_eq!(s.asked(), asked, "{genre}");
    assert_eq!(mb.count(), 0, "{genre}");
}

#[tokio::test]
async fn a_genre_known_to_the_directory_makes_one_call_1132() {
    assert_asked("Rock", &["rock"]).await;
    assert_asked("Hip Hop", &["hip hop"]).await;
}

#[tokio::test]
async fn a_genre_made_of_several_gives_the_radio_of_one_1132() {
    assert_asked("Rap/Hip Hop", &["rap/hip hop", "rap"]).await;
    assert_asked("Zeuhl|Hip Hop", &["zeuhl|hip hop", "zeuhl", "hip hop"]).await;
    assert_asked(
        "Alternative, Rap/Hip Hop",
        &["alternative, rap/hip hop", "alternative"],
    )
    .await;
}

#[tokio::test]
async fn a_precise_genre_gives_the_radio_of_a_wider_one_1132() {
    assert_asked("Speed Metal", &["speed metal", "metal"]).await;
    // every part before a wider one, the more precise first
    assert_asked(
        "Old Slow Metal / Zeuhl Pop",
        &[
            "old slow metal / zeuhl pop",
            "old slow metal",
            "zeuhl pop",
            "slow metal",
            "metal",
        ],
    )
    .await;
}

#[tokio::test]
async fn r_and_b_is_not_cut_in_two_1132() {
    assert_asked("R&B", &["r&b", "rnb"]).await;
    assert_asked("Soul R & B", &["soul r & b", "soul rnb", "rnb"]).await;
    // the end of a word and the start of another are not R&B
    assert_asked("Guitar&Pop", &["guitar&pop", "guitar", "pop"]).await;
    assert_asked(
        "Guitar&Bass/Pop",
        &["guitar&bass/pop", "guitar", "bass", "pop"],
    )
    .await;
}

#[tokio::test]
async fn a_genre_that_works_comes_before_the_parts_of_another_1132() {
    let mb = fake_mb(&[Mb::Busy(1)]).await;
    let tracks = [
        ("Band", "Band", Some("Speed Metal; Speed Metal")),
        ("Band", "Band", Some("Rock")),
    ];
    let s = server(&tracks, &mb, true).await;
    let (_, body) = radio(&s, "Band").await;
    assert_eq!(body["tag"], "rock", "{body}");
    assert_eq!(s.asked(), ["speed metal", "rock"]);
}

#[tokio::test]
async fn a_genre_without_a_radio_makes_eight_calls_at_most_1132() {
    let (s, _mb) = artist_with("a b c d/e f g h, i j k l/a b c d", true).await;
    s.state.settings.write().unwrap().musicbrainz.enabled = false;
    let msg = plain_message(radio(&s, "Band").await);
    assert!(msg.contains("Aucune radio"), "{msg}");
    let asked = s.asked();
    assert_eq!(asked.len(), 8, "{asked:?}");
    assert_eq!(asked[1..4], ["a b c d", "e f g h", "i j k l"]);
}

#[tokio::test]
async fn a_musicbrainz_tag_follows_the_same_rule_1132() {
    let mb = fake_mb(&[Mb::Tags(&["Speed Metal"])]).await;
    let s = server(&[], &mb, true).await;
    let (status, body) = radio(&s, "Band").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["tag"], "metal");
}

#[tokio::test]
async fn one_failed_directory_call_does_not_end_the_search_1132() {
    let (s, _mb) = artist_with("Broken; Rock", true).await;
    let (status, body) = radio(&s, "Band").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["tag"], "rock");
    assert_eq!(s.asked(), ["broken", "rock"]);

    // no radio, but one answer is missing: the directory is named
    let (s, _mb) = artist_with("Broken; Zeuhl", true).await;
    let msg = plain_message(radio(&s, "Band").await);
    assert!(msg.contains("annuaire"), "{msg}");
    assert_eq!(s.asked(), ["broken", "zeuhl"]);
}

#[tokio::test]
async fn a_directory_that_is_down_costs_two_calls_1132() {
    let (s, mb) = artist_with("Metal; Pop; Rock", false).await;
    let msg = plain_message(radio(&s, "Band").await);
    assert!(msg.contains("annuaire"), "{msg}");
    assert_eq!(s.asked(), ["metal", "pop"]);
    assert_eq!(mb.count(), 0);
}

#[tokio::test]
async fn requests_made_together_stay_one_second_apart_1132() {
    let mb = fake_mb(&[Mb::Tags(&["punk"])]).await;
    let s = server(&[], &mb, true).await;
    let (a, b, c) = tokio::join!(radio(&s, "One"), radio(&s, "Two"), radio(&s, "Three"));
    assert_eq!((a.0, b.0, c.0), (200, 200, 200));
    let mut calls = mb.calls.lock().unwrap().clone();
    calls.sort();
    for pair in calls.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(gap >= Duration::from_millis(1000), "{gap:?}");
    }
}
