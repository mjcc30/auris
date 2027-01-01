//! Integration tests of settings (GET/PUT /api/settings) and advanced system
//! endpoints: storage, logs, factory reset, power (reboot/shutdown).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use auris_core::{Settings, Source};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, PowerAction, router};

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

struct Fixture {
    base: String,
    root: std::path::PathBuf,
    sink_calls: Arc<Mutex<Vec<Settings>>>,
    power_calls: Arc<Mutex<Vec<PowerAction>>>,
    engine: Arc<PlayerEngine>,
}

async fn spawn(power_control: bool) -> Fixture {
    let root = unique_tmp("websettings");
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    std::fs::write(music.join("t1.wav"), b"RIFF....").unwrap();
    // fake log file
    let logs = root.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(
        logs.join("auris.log"),
        "2026-01-01 INFO ligne-test\n2026-01-01 INFO autre\n",
    )
    .unwrap();

    let src = Source::new_local("local1", music.to_str().unwrap());
    let sources = Arc::new(SourcesManager::with_data_dir(vec![src], Some(root.clone())).unwrap());
    let library = Arc::new(Library::open(&root, sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));

    let sink_calls: Arc<Mutex<Vec<Settings>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_calls2 = sink_calls.clone();
    let settings_sink = Arc::new(move |st: &Settings| {
        sink_calls2.lock().unwrap().push(st.clone());
    });
    let power_calls: Arc<Mutex<Vec<PowerAction>>> = Arc::new(Mutex::new(Vec::new()));
    let power_calls2 = power_calls.clone();
    let power_ops = Arc::new(move |a: PowerAction| -> Result<(), String> {
        power_calls2.lock().unwrap().push(a);
        Ok(())
    });

    let mut state = AppState::new(engine.clone(), library, sources, updater, root.clone());
    state.settings_sink = Some(settings_sink);
    state.power_control = power_control;
    state.power_ops = Some(power_ops);
    state.log_path = Some(logs.join("auris.log"));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    Fixture {
        base: format!("http://{addr}"),
        root,
        sink_calls,
        power_calls,
        engine,
    }
}

#[tokio::test]
async fn get_settings_defauts() {
    let f = spawn(false).await;
    let http = reqwest::Client::new();
    let s: Settings = http
        .get(format!("{}/api/settings", f.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(s.playback.max_volume, 100);
    assert_eq!(s.appearance.accent, "#D4AF37");
    assert_eq!(s.appearance.theme, "dark");
    assert_eq!(s.system.device_name, "auris");
    assert!(s.playback.stream_cache_enabled);
}

#[tokio::test]
async fn stream_cache_status_and_clear() {
    let f = spawn(false).await;
    let cache_dir = f.root.join("cache").join("streams");
    std::fs::create_dir_all(&cache_dir).unwrap();
    std::fs::write(cache_dir.join("fixture.audio"), [1, 2, 3, 4]).unwrap();
    let http = reqwest::Client::new();

    let status: serde_json::Value = http
        .get(format!("{}/api/stream-cache", f.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status["enabled"], true);
    assert_eq!(status["bytes"], 4);
    assert_eq!(status["files"], 1);
    assert_eq!(status["quota_bytes"], 2 * 1024 * 1024 * 1024u64);

    let cleared: serde_json::Value = http
        .delete(format!("{}/api/stream-cache", f.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(cleared["bytes"], 0);
    assert_eq!(cleared["files"], 0);
    // on Windows, an open `library.sqlite` cannot be removed
    let _ = std::fs::remove_dir_all(&f.root);
}

#[tokio::test]
async fn put_settings_valide_persiste_et_applique_au_moteur() {
    let f = spawn(false).await;
    let http = reqwest::Client::new();
    let mut s: Settings = http
        .get(format!("{}/api/settings", f.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    s.playback.max_volume = 60;
    s.appearance.theme = "light".into();
    s.appearance.accent = "#FF8800".into();
    let back: Settings = http
        .put(format!("{}/api/settings", f.base))
        .json(&s)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(back.playback.max_volume, 60);
    // persistence via the sink
    {
        let calls = f.sink_calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].playback.max_volume, 60);
    }
    // applied to the engine (async command: we wait a bit)
    let mut ok = false;
    for _ in 0..40 {
        if f.engine.state().max_volume == 60 {
            ok = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(ok, "le moteur doit refléter max_volume=60");
}

#[tokio::test]
async fn put_settings_invalides_refuses_400() {
    let f = spawn(false).await;
    let http = reqwest::Client::new();
    let mut s: Settings = http
        .get(format!("{}/api/settings", f.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    s.playback.max_volume = 0;
    let r = http
        .put(format!("{}/api/settings", f.base))
        .json(&s)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);

    let mut s2: Settings = http
        .get(format!("{}/api/settings", f.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    s2.appearance.accent = "rouge".into();
    let r = http
        .put(format!("{}/api/settings", f.base))
        .json(&s2)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    // no sink called for rejected requests
    assert!(f.sink_calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn storage_et_logs() {
    let f = spawn(false).await;
    let http = reqwest::Client::new();

    let st: serde_json::Value = http
        .get(format!("{}/api/system/storage", f.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(st["used_bytes"].as_u64().unwrap() > 0);
    assert!(st["total_bytes"].as_u64().unwrap() > st["free_bytes"].as_u64().unwrap());
    assert!(st["data_dir"].as_str().unwrap().contains("websettings"));

    let logs = http
        .get(format!("{}/api/system/logs", f.base))
        .send()
        .await
        .unwrap();
    assert_eq!(logs.status(), 200);
    let body = logs.text().await.unwrap();
    assert!(body.contains("ligne-test"));
}

#[tokio::test]
async fn reset_exige_confirmation_puis_vide_la_bibliotheque() {
    let f = spawn(false).await;
    let http = reqwest::Client::new();

    let r = http
        .post(format!("{}/api/system/reset", f.base))
        .json(&serde_json::json!({ "confirm": "non" }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    let exists = |name: &str| f.root.join(name).exists();
    assert!(exists("library") || exists("library.sqlite"));
    assert!(f.root.join("library-covers").exists());

    let r = http
        .post(format!("{}/api/system/reset", f.base))
        .json(&serde_json::json!({ "confirm": "RESET" }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let body: serde_json::Value = r.json().await.unwrap();
    assert_eq!(body["ok"], true);
    assert!(
        !f.root.join("library").exists(),
        "la bibliothèque doit être supprimée"
    );
    assert!(!f.root.join("library-covers").exists());
}

#[tokio::test]
async fn alimentation_bloquee_sans_power_control_puis_ok_avec_mock() {
    // without power_control -> 403
    let f = spawn(false).await;
    let http = reqwest::Client::new();
    let r = http
        .post(format!("{}/api/system/reboot", f.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(f.power_calls.lock().unwrap().is_empty());

    // with power_control + mock -> 200 and action recorded
    let f2 = spawn(true).await;
    let r = http
        .post(format!("{}/api/system/reboot", f2.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let r = http
        .post(format!("{}/api/system/shutdown", f2.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let calls = f2.power_calls.lock().unwrap();
    assert_eq!(
        calls.as_slice(),
        &[PowerAction::Reboot, PowerAction::Shutdown]
    );
}

#[tokio::test]
async fn power_endpoints_return_http_error_when_command_fails_771() {
    let root = unique_tmp("webpowerfail");
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    let src = Source::new_local("local1", music.to_str().unwrap());
    let sources = Arc::new(SourcesManager::with_data_dir(vec![src], Some(root.clone())).unwrap());
    let library = Arc::new(Library::open(&root, sources.clone()).unwrap());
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
    state.power_control = true;
    state.power_ops = Some(Arc::new(|action| match action {
        PowerAction::Reboot => Err("Call to Reboot failed: Access denied".into()),
        PowerAction::Shutdown => Err("shutdown: command failed".into()),
    }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    let base = format!("http://{addr}");
    let http = reqwest::Client::new();

    let r = http
        .post(format!("{base}/api/system/reboot"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    let body: serde_json::Value = r.json().await.unwrap();
    assert!(
        body["error"]
            .as_str()
            .unwrap_or("")
            .contains("Access denied"),
        "{body}"
    );

    let r = http
        .post(format!("{base}/api/system/shutdown"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 500);
    let body: serde_json::Value = r.json().await.unwrap();
    assert!(
        body["error"]
            .as_str()
            .unwrap_or("")
            .contains("command failed"),
        "{body}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn secrets_masked_in_get_and_put_and_preserved_on_roundtrip() {
    let f = spawn(false).await;
    let http = reqwest::Client::new();

    let acc_tok = "acc-token-fixture";
    let lf_api = "a".repeat(32);
    let lf_sec = "lf-secret-fixture";
    let lf_sk = "lf-session-fixture";
    let lb_tok = "lb-token-fixture";
    let sp_val = "sp-value-fixture";
    let all_clear = [acc_tok, lf_api.as_str(), lf_sec, lf_sk, lb_tok, sp_val];

    // 1. Default settings keep empty secrets empty (never masked).
    let mut s: Settings = http
        .get(format!("{}/api/settings", f.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(s.system.access_token, None);
    assert_eq!(s.lastfm.api_key, "");
    assert_eq!(s.lastfm.shared_secret, "");
    assert_eq!(s.lastfm.session_key, "");
    assert_eq!(s.listenbrainz.user_token, "");
    assert_eq!(s.spotify.password, "");

    // 2. Store all 6 secrets via PUT /api/settings -> response must mask all of them.
    s.system.access_token = Some(acc_tok.into());
    s.lastfm.enabled = true;
    s.lastfm.api_key = lf_api.clone();
    s.lastfm.shared_secret = lf_sec.into();
    s.lastfm.session_key = lf_sk.into();
    s.listenbrainz.enabled = true;
    s.listenbrainz.user_token = lb_tok.into();
    s.spotify.enabled = true;
    s.spotify.username = "alice".into();
    s.spotify.password = sp_val.into();

    let put_resp = http
        .put(format!("{}/api/settings", f.base))
        .json(&s)
        .send()
        .await
        .unwrap();
    assert_eq!(put_resp.status(), 200);
    let put_text = put_resp.text().await.unwrap();
    for clear in all_clear {
        assert!(
            !put_text.contains(clear),
            "PUT /api/settings leaked clear-text secret: {clear}"
        );
    }
    let put_s: Settings = serde_json::from_str(&put_text).unwrap();
    assert_eq!(put_s.system.access_token.as_deref(), Some("********"));
    assert_eq!(put_s.lastfm.api_key, "********");
    assert_eq!(put_s.lastfm.shared_secret, "********");
    assert_eq!(put_s.lastfm.session_key, "********");
    assert_eq!(put_s.listenbrainz.user_token, "********");
    assert_eq!(put_s.spotify.password, "********");
    assert_eq!(put_s.spotify.username, "alice");

    // 3. GET /api/settings must never return any secret in clear text.
    let get_resp = http
        .get(format!("{}/api/settings", f.base))
        .bearer_auth(acc_tok)
        .send()
        .await
        .unwrap();
    assert_eq!(get_resp.status(), 200);
    let get_text = get_resp.text().await.unwrap();
    for clear in all_clear {
        assert!(
            !get_text.contains(clear),
            "GET /api/settings leaked clear-text secret: {clear}"
        );
    }
    let mut masked: Settings = serde_json::from_str(&get_text).unwrap();
    assert_eq!(masked.system.access_token.as_deref(), Some("********"));
    assert_eq!(masked.lastfm.api_key, "********");
    assert_eq!(masked.lastfm.shared_secret, "********");
    assert_eq!(masked.lastfm.session_key, "********");
    assert_eq!(masked.listenbrainz.user_token, "********");
    assert_eq!(masked.spotify.password, "********");

    // 4. Round-trip PUT with masked values + unrelated edit preserves all stored secrets
    //    and passes validation (including 32-hex lastfm.api_key).
    masked.playback.max_volume = 75;
    let rt_resp = http
        .put(format!("{}/api/settings", f.base))
        .bearer_auth(acc_tok)
        .json(&masked)
        .send()
        .await
        .unwrap();
    assert_eq!(rt_resp.status(), 200);
    let rt_s: Settings = rt_resp.json().await.unwrap();
    assert_eq!(rt_s.playback.max_volume, 75);
    assert_eq!(rt_s.lastfm.api_key, "********");
    {
        let calls = f.sink_calls.lock().unwrap();
        let saved = calls.last().unwrap();
        assert_eq!(saved.system.access_token.as_deref(), Some(acc_tok));
        assert_eq!(saved.lastfm.api_key, lf_api);
        assert_eq!(saved.lastfm.shared_secret, lf_sec);
        assert_eq!(saved.lastfm.session_key, lf_sk);
        assert_eq!(saved.listenbrainz.user_token, lb_tok);
        assert_eq!(saved.spotify.password, sp_val);
    }

    // 5. Update one secret and clear two others while keeping the rest masked.
    let lb_updated = "lb-token-updated";
    masked.listenbrainz.user_token = lb_updated.into();
    masked.spotify.password = String::new();
    masked.system.access_token = Some(String::new());
    let upd_resp = http
        .put(format!("{}/api/settings", f.base))
        .bearer_auth(acc_tok)
        .json(&masked)
        .send()
        .await
        .unwrap();
    assert_eq!(upd_resp.status(), 200);
    {
        let calls = f.sink_calls.lock().unwrap();
        let saved = calls.last().unwrap();
        assert_eq!(saved.system.access_token, None);
        assert_eq!(saved.spotify.password, "");
        assert_eq!(saved.listenbrainz.user_token, lb_updated);
        assert_eq!(saved.lastfm.api_key, lf_api);
        assert_eq!(saved.lastfm.shared_secret, lf_sec);
        assert_eq!(saved.lastfm.session_key, lf_sk);
    }

    // 6. GET without auth (access_token was cleared) reflects cleared vs masked fields.
    let mut after: Settings = http
        .get(format!("{}/api/settings", f.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(after.system.access_token, None);
    assert_eq!(after.spotify.password, "");
    assert_eq!(after.listenbrainz.user_token, "********");
    assert_eq!(after.lastfm.api_key, "********");

    // 7. Echoing mask for an empty secret never stores literal "********".
    after.spotify.password = "********".into();
    let keep_empty = http
        .put(format!("{}/api/settings", f.base))
        .json(&after)
        .send()
        .await
        .unwrap();
    assert_eq!(keep_empty.status(), 200);
    {
        let calls = f.sink_calls.lock().unwrap();
        let saved = calls.last().unwrap();
        assert_eq!(saved.spotify.password, "");
    }
    let _ = std::fs::remove_dir_all(&f.root);
}
