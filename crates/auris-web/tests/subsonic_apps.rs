//! What the apps keep on the server (#1086): covers of every kind of id,
//! plays sent late, the saved play queue, the scan they start.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use auris_core::{Source, Track, read_zip};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n rest";
const GIF: &[u8] = b"GIF89a rest";

struct Server {
    http: reqwest::Client,
    base: String,
    root: PathBuf,
    library: Arc<Library>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Server {
    async fn start() -> Self {
        let root = std::env::temp_dir().join(format!("auris-subapps-{}", uuid::Uuid::new_v4()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let mut src = Source::new_local("local1", music.to_str().unwrap());
        src.id = "local1".into();
        let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
        let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library.clone(), sources, updater, root.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, router(state)).await.unwrap();
        });
        Self {
            http: reqwest::Client::new(),
            base,
            root,
            library,
        }
    }

    fn track(&self, title: &str) -> String {
        let mut t = Track::new(format!("src://local1/{title}.flac"), "local1".into());
        t.title = title.into();
        t.finalize_keys();
        self.library.upsert_track(&t).unwrap();
        t.id
    }

    async fn rest(&self, method: &str, params: &[(&str, &str)]) -> Value {
        let url = format!("{}/rest/{method}?f=json&u=me&c=TestApp", self.base);
        let r = self.http.get(url).query(params).send().await.unwrap();
        let v: Value = r.json().await.unwrap();
        v["subsonic-response"].clone()
    }

    async fn ok(&self, method: &str, params: &[(&str, &str)]) -> Value {
        let r = self.rest(method, params).await;
        assert_eq!(r["status"], "ok", "{method} {params:?}: {r}");
        r
    }

    async fn error(&self, method: &str, params: &[(&str, &str)]) -> u64 {
        let r = self.rest(method, params).await;
        assert_eq!(r["status"], "failed", "{method} {params:?}: {r}");
        r["error"]["code"].as_u64().unwrap()
    }

    /// Track ids and dates, oldest first.
    fn history(&self) -> Vec<(String, i64)> {
        let mut h = self.library.history(1000);
        h.reverse();
        h.into_iter().map(|e| (e.track_id, e.played_at)).collect()
    }

    async fn wait_scan(&self) {
        for _ in 0..200 {
            if !self.library.scan_status().running {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the scan never ends");
    }
}

fn entries(answer: &Value) -> Vec<&str> {
    let list = answer["playQueue"]["entry"].as_array().unwrap();
    list.iter().map(|e| e["id"].as_str().unwrap()).collect()
}

// ---------- covers ----------

/// A silent MP3 frame behind an ID3v2 tag with a picture.
fn mp3_with_cover(title: &str, picture: &[u8]) -> Vec<u8> {
    let frame = |id: &str, body: &[u8]| {
        let size = (body.len() as u32).to_be_bytes();
        [id.as_bytes(), &size, &[0, 0], body].concat()
    };
    let text = |id: &str, value: &str| frame(id, &[b"\0", value.as_bytes()].concat());
    let tags = [
        text("TIT2", title),
        text("TPE1", "Alpha"),
        text("TALB", "First"),
        frame("APIC", &[&b"\0image/png\0\x03\0"[..], picture].concat()),
    ]
    .concat();
    let n = tags.len();
    let size = [n >> 21, n >> 14, n >> 7, n].map(|b| (b & 0x7f) as u8);
    let mut silence = vec![0u8; 417];
    silence[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
    [&b"ID3\x03\0\0"[..], &size, &tags, &silence.repeat(40)].concat()
}

#[tokio::test]
async fn a_cover_is_found_by_song_album_and_artist() {
    let s = Server::start().await;
    std::fs::write(s.root.join("music/a.mp3"), mp3_with_cover("One", PNG)).unwrap();
    s.library.scan_all().unwrap();
    s.wait_scan().await;
    let song = s.library.tracks()[0].id.clone();
    let album = s.library.albums()[0].id.clone();
    let artist = s.library.artists()[0].id.clone();
    for id in [&song, &album, &artist] {
        for size in ["", "&size=100"] {
            let url = format!("{}/rest/getCoverArt?id={id}{size}", s.base);
            let r = s.http.get(url).send().await.unwrap();
            assert_eq!(r.status(), 200);
            assert_eq!(r.headers()["content-type"], "image/png");
            assert_eq!(&r.bytes().await.unwrap()[..], PNG);
        }
    }
}

#[tokio::test]
async fn a_cover_says_its_real_type() {
    let s = Server::start().await;
    let id = s.track("a");
    for (picture, want) in [
        (PNG, "image/png"),
        (GIF, "image/gif"),
        (b"\xff\xd8\xff\xe0 rest", "image/jpeg"),
        (b"RIFF\0\0\0\0WEBP rest", "image/webp"),
    ] {
        s.library.put_cover(&id, picture).unwrap();
        let url = format!("{}/rest/getCoverArt?id={id}", s.base);
        let r = s.http.get(url).send().await.unwrap();
        assert_eq!(r.headers()["content-type"], want);
    }
}

// ---------- scrobble ----------

#[tokio::test]
async fn late_plays_take_their_place_in_the_history() {
    let s = Server::start().await;
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|t| s.track(t));
    s.ok("scrobble", &[("id", &c), ("time", "1700000300000")])
        .await;
    // two plays of an offline trip, each with its own time, in any order
    s.ok(
        "scrobble",
        &[
            ("id", &b),
            ("id", &a),
            ("time", "1700000200999"),
            ("time", "1700000100000"),
        ],
    )
    .await;
    let mut want = vec![
        (a.clone(), 1_700_000_100),
        (b.clone(), 1_700_000_200),
        (c.clone(), 1_700_000_300),
    ];
    assert_eq!(s.history(), want);

    // the client did not get the answer and sends it again
    s.ok("scrobble", &[("id", &a), ("time", "1700000100000")])
        .await;
    assert_eq!(s.history(), want);
    // the same song later is another play
    s.ok("scrobble", &[("id", &c), ("time", "1700000600000")])
        .await;
    want.push((c.clone(), 1_700_000_600));
    assert_eq!(s.history(), want);

    // no time: now
    let before = chrono::Utc::now().timestamp();
    s.ok("scrobble", &[("id", &d), ("id", &a)]).await;
    let h = s.history();
    assert_eq!((&h[4].0, &h[5].0), (&d, &a));
    assert!(h[4].1 >= before && h[5].1 >= before);
}

#[tokio::test]
async fn a_time_belongs_to_the_id_of_the_same_rank() {
    let s = Server::start().await;
    let [a, b] = ["a", "b"].map(|t| s.track(t));
    let before = chrono::Utc::now().timestamp();
    s.ok(
        "scrobble",
        &[
            ("id", &a),
            ("id", &b),
            ("time", ""),
            ("time", "1700000100000"),
        ],
    )
    .await;
    let h = s.history();
    assert_eq!(h[0], (b, 1_700_000_100));
    assert_eq!(h[1].0, a);
    assert!(h[1].1 >= before);
}

#[tokio::test]
async fn a_time_that_is_not_a_date_counts_the_play_now() {
    let s = Server::start().await;
    let in_two_days = (chrono::Utc::now().timestamp_millis() + 2 * 86_400_000).to_string();
    let wrong = [
        "0",
        "4027", // the position in the song
        "-5",
        "1700000000", // seconds
        "99999999999999999999",
        &in_two_days,
    ];
    let ids: Vec<String> = (0..=wrong.len())
        .map(|n| s.track(&format!("t{n}")))
        .collect();
    // the last pair is a real date: it keeps it
    let mut params: Vec<(&str, &str)> = ids.iter().map(|id| ("id", id.as_str())).collect();
    params.extend(wrong.map(|time| ("time", time)));
    params.push(("time", "1700000100000"));
    let before = chrono::Utc::now().timestamp();
    s.ok("scrobble", &params).await;
    let h = s.history();
    assert_eq!(h.len(), ids.len());
    assert_eq!(h[0], (ids[wrong.len()].clone(), 1_700_000_100));
    let now = before..=chrono::Utc::now().timestamp();
    assert!(h[1..].iter().all(|e| now.contains(&e.1)), "{h:?}");

    // a phone a little ahead of the server
    let soon = (chrono::Utc::now().timestamp_millis() + 3_600_000).to_string();
    let a = s.track("soon");
    s.ok("scrobble", &[("id", &a), ("time", &soon)]).await;
    let at = s.history().into_iter().find(|e| e.0 == a).unwrap().1;
    assert!(at <= chrono::Utc::now().timestamp());
}

#[tokio::test]
async fn an_app_that_sends_the_position_has_its_plays_counted() {
    let s = Server::start().await;
    let a = s.track("a");
    s.ok("scrobble", &[("id", &a), ("time", "1700000100000")])
        .await;
    let start = [("id", a.as_str()), ("time", "0"), ("submission", "false")];
    s.ok("scrobble", &start).await;
    assert_eq!(s.history().len(), 1);
    // the same song again: another play, not a duplicate of the last one
    s.ok("scrobble", &[("id", &a), ("time", "4027")]).await;
    assert_eq!(s.history().len(), 2);
}

#[tokio::test]
async fn a_time_that_is_not_a_number_writes_nothing() {
    let s = Server::start().await;
    let [a, b] = ["a", "b"].map(|t| s.track(t));
    for time in ["abc", "1e12", "1700000100000.5", "-"] {
        let code = s
            .error(
                "scrobble",
                &[
                    ("id", &a),
                    ("id", &b),
                    ("time", "1700000100000"),
                    ("time", time),
                ],
            )
            .await;
        assert_eq!(code, 0, "{time}");
    }
    assert!(s.history().is_empty());
}

#[tokio::test]
async fn a_deleted_song_does_not_lose_the_other_plays() {
    let s = Server::start().await;
    let a = s.track("a");
    s.ok(
        "scrobble",
        &[
            ("id", "gone"),
            ("id", &a),
            ("time", "1700000100000"),
            ("time", "1700000200000"),
        ],
    )
    .await;
    assert_eq!(s.history(), [(a, 1_700_000_200)]);
    assert_eq!(s.error("scrobble", &[("id", "gone")]).await, 70);
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_sent_together_are_all_kept() {
    let s = Server::start().await;
    let ids: Vec<String> = (0..30).map(|n| s.track(&format!("t{n}"))).collect();
    let sent = ids.iter().enumerate().map(|(n, id)| {
        let time = (1_700_000_000_000u64 + n as u64 * 1000).to_string();
        let s = &s;
        async move { s.ok("scrobble", &[("id", id), ("time", &time)]).await }
    });
    futures_util::future::join_all(sent).await;
    let kept: Vec<String> = s.history().into_iter().map(|(id, _)| id).collect();
    assert_eq!(kept, ids);
}

#[tokio::test]
async fn a_restored_history_keeps_its_order() {
    let s = Server::start().await;
    let [a, b, c] = ["a", "b", "c"].map(|t| s.track(t));
    for (id, time) in [(&a, "1700000100000"), (&c, "1700000300000")] {
        s.ok("scrobble", &[("id", id), ("time", time)]).await;
    }
    let before = s.history();
    let zip = format!("{}/api/settings/backup", s.base);
    let zip = s.http.get(zip).send().await.unwrap().bytes().await.unwrap();
    let restore = format!("{}/api/settings/restore", s.base);
    let r = s.http.post(restore).body(zip).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(s.history(), before);
    s.ok("scrobble", &[("id", &b), ("time", "1700000200000")])
        .await;
    let order: Vec<String> = s.history().into_iter().map(|(id, _)| id).collect();
    assert_eq!(order, [a, b, c]);
}

// ---------- play queue ----------

#[tokio::test]
async fn the_play_queue_comes_back_as_it_was_saved() {
    let s = Server::start().await;
    let [a, b] = ["a", "b"].map(|t| s.track(t));
    // nothing saved yet
    let r = s.ok("getPlayQueue", &[]).await;
    assert_eq!(r.get("playQueue"), None);

    let player = format!("{}/api/state", s.base);
    let playing = || async {
        let r = s.http.get(&player).send().await.unwrap();
        let v: Value = r.json().await.unwrap();
        (
            v["queue"].clone(),
            v["current"].clone(),
            v["status"].clone(),
        )
    };
    let before = playing().await;
    s.ok(
        "savePlayQueue",
        &[
            ("id", &a),
            ("id", &b),
            ("id", &a),
            ("current", &b),
            ("position", "61234"),
        ],
    )
    .await;
    let r = s.ok("getPlayQueue", &[]).await;
    assert_eq!(entries(&r), [&a, &b, &a]);
    let q = &r["playQueue"];
    assert_eq!(q["current"], json!(b));
    assert_eq!(q["position"], 61234);
    assert_eq!(q["username"], "me");
    assert_eq!(q["changedBy"], "TestApp");
    let changed = chrono::DateTime::parse_from_rfc3339(q["changed"].as_str().unwrap()).unwrap();
    assert!((chrono::Utc::now().timestamp() - changed.timestamp()).abs() < 60);
    // it is not what Auris plays
    assert_eq!(playing().await, before);

    // a call without ids clears it
    s.ok("savePlayQueue", &[]).await;
    let r = s.ok("getPlayQueue", &[]).await;
    assert_eq!(r.get("playQueue"), None);
}

#[tokio::test]
async fn a_long_queue_fits_in_a_form_post() {
    let s = Server::start().await;
    let ids: Vec<String> = (0..500).map(|n| s.track(&format!("t{n}"))).collect();
    let form: Vec<String> = ids.iter().map(|id| format!("id={id}")).collect();
    let body = format!("{}&current={}", form.join("&"), ids[499]);
    let r = s
        .http
        .post(format!("{}/rest/savePlayQueue?f=json&u=me", s.base))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .unwrap();
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["subsonic-response"]["status"], "ok");
    let r = s.ok("getPlayQueue", &[]).await;
    assert_eq!(entries(&r), ids);
    assert_eq!(r["playQueue"]["position"], 0);
}

#[tokio::test]
async fn a_queue_without_a_valid_current_is_refused() {
    let s = Server::start().await;
    let [a, b] = ["a", "b"].map(|t| s.track(t));
    s.ok("savePlayQueue", &[("id", &a), ("current", &a)]).await;
    assert_eq!(s.error("savePlayQueue", &[("id", &b)]).await, 10);
    let other = [("id", b.as_str()), ("current", a.as_str())];
    assert_eq!(s.error("savePlayQueue", &other).await, 0);
    let r = s.ok("getPlayQueue", &[]).await;
    assert_eq!(entries(&r), [&a]);
}

#[tokio::test]
async fn songs_that_are_gone_leave_the_queue() {
    let s = Server::start().await;
    let [a, b] = ["a", "b"].map(|t| s.track(t));
    let ids = [("id", "gone"), ("id", a.as_str()), ("id", b.as_str())];
    let save = async |current: &str| {
        let params = [&ids[..], &[("current", current), ("position", "5000")]].concat();
        s.ok("savePlayQueue", &params).await;
        s.ok("getPlayQueue", &[]).await
    };
    let r = save(&b).await;
    assert_eq!(entries(&r), [&a, &b]);
    assert_eq!(r["playQueue"]["current"], json!(b));
    assert_eq!(r["playQueue"]["position"], 5000);
    // the position belonged to the missing song
    let r = save("gone").await;
    assert_eq!(entries(&r), [&a, &b]);
    assert_eq!(r["playQueue"].get("current"), None);
    assert_eq!(r["playQueue"]["position"], 0);
}

#[tokio::test]
async fn the_play_queue_is_in_the_backup() {
    let s = Server::start().await;
    let a = s.track("a");
    s.ok(
        "savePlayQueue",
        &[("id", &a), ("current", &a), ("position", "7")],
    )
    .await;
    let saved = s.ok("getPlayQueue", &[]).await;
    let zip = format!("{}/api/settings/backup", s.base);
    let zip = s.http.get(zip).send().await.unwrap().bytes().await.unwrap();
    let names: Vec<String> = read_zip(&zip).unwrap().into_iter().map(|f| f.0).collect();
    assert!(names.contains(&"data/app_queue.json".into()), "{names:?}");

    s.ok("savePlayQueue", &[]).await;
    let restore = format!("{}/api/settings/restore", s.base);
    let r = s.http.post(restore).body(zip).send().await.unwrap();
    let r: Value = r.json().await.unwrap();
    assert_eq!(r["restored"]["app_queue"], true);
    let r = s.ok("getPlayQueue", &[]).await;
    assert_eq!(r["playQueue"], saved["playQueue"]);
}

// ---------- system ----------

#[tokio::test]
async fn start_scan_finds_new_files() {
    let s = Server::start().await;
    std::fs::write(s.root.join("music/a.mp3"), mp3_with_cover("One", PNG)).unwrap();
    let r = s.ok("startScan", &[]).await;
    assert_eq!(r["scanStatus"]["scanning"], true);
    // a second call while it runs is not an error
    s.ok("startScan", &[]).await;
    s.wait_scan().await;
    let r = s.ok("getScanStatus", &[]).await;
    assert_eq!(r["scanStatus"], json!({ "scanning": false, "count": 1 }));
}
