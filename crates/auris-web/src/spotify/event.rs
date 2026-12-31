//! Playback events of librespot: the `--onevent` script and its webhook.

use std::path::{Path, PathBuf};

use axum::{Json, extract::State};
use serde::Deserialize;

use super::{SpotStatus, err, push_log};
use crate::{ApiResult, AppState};

/// Librespot gets the key in its environment, and its script inherits it (#991).
pub(super) const EVENT_KEY_ENV: &str = "AURIS_EVENT_KEY";
pub(super) const EVENT_KEY_HEADER: &str = "x-auris-event-key";

/// Writes the `--onevent` script that relays librespot events to the API.
/// The key goes to curl through its standard input: other accounts can read
/// the script and the command lines. For the same reason the .cmd uses `!…!`,
/// which only the inner cmd expands: `%…%` would be in its command line.
pub(super) fn write_event_script(data_dir: &Path, port: u16) -> ApiResult<PathBuf> {
    std::fs::create_dir_all(data_dir).map_err(|e| err(format!("data-dir: {e}")))?;
    let (name, content) = if cfg!(windows) {
        (
            "auris-spotify-event.cmd",
            format!(
                "@echo off\r\nsetlocal DisableDelayedExpansion\r\ncmd /d /v:on /c \"echo {EVENT_KEY_HEADER}: !{EVENT_KEY_ENV}!\" | curl -s -X POST \"http://127.0.0.1:{port}/api/spotify/event\" -H @- -H \"Content-Type: application/json\" -d \"{{\\\"event\\\":\\\"%PLAYER_EVENT%\\\",\\\"track_id\\\":\\\"%TRACK_ID%\\\",\\\"position_ms\\\":\\\"%POSITION_MS%\\\"}}\" >nul 2>&1\r\n"
            ),
        )
    } else {
        (
            "auris-spotify-event.sh",
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"{EVENT_KEY_HEADER}: ${EVENT_KEY_ENV}\" | curl -s -X POST \"http://127.0.0.1:{port}/api/spotify/event\" -H @- -H \"Content-Type: application/json\" -d \"{{\\\"event\\\":\\\"$PLAYER_EVENT\\\",\\\"track_id\\\":\\\"$TRACK_ID\\\",\\\"position_ms\\\":\\\"$POSITION_MS\\\"}}\" >/dev/null 2>&1\n"
            ),
        )
    };
    let path = data_dir.join(name);
    std::fs::write(&path, content).map_err(|e| err(format!("écriture {}: {e}", path.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    Ok(path)
}

#[derive(Deserialize)]
pub(super) struct SpotEvent {
    event: Option<String>,
    track_id: Option<String>,
    position_ms: Option<String>,
}

/// Webhook called by the librespot `--onevent` script on each event.
pub(super) async fn post_event(
    State(s): State<AppState>,
    body: Option<Json<SpotEvent>>,
) -> ApiResult<Json<SpotStatus>> {
    let ev = body
        .as_ref()
        .and_then(|b| b.event.clone())
        .unwrap_or_default();
    let track_id = body.as_ref().and_then(|b| b.track_id.clone());
    let position_ms = body.as_ref().and_then(|b| b.position_ms.clone());
    s.spotify.with_status(|st| {
        st.last_event = Some(ev.clone());
        if let Some(t) = &track_id {
            st.track_id = Some(t.clone());
        }
        if let Some(p) = &position_ms {
            st.position_ms = Some(p.clone());
        }
        push_log(&mut st.log, format!("event: {ev}"));
    });
    // On "Playing", we pause the Auris engine: librespot outputs on the
    // same sound card, both cannot play at the same time.
    if ev.eq_ignore_ascii_case("playing") {
        s.engine.pause();
    }
    Ok(Json(s.spotify.status()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn event_script_contient_le_port() {
        let dir = std::env::temp_dir().join(format!("auris-spotify-test-{}", std::process::id()));
        let p = match write_event_script(&dir, 3999) {
            Ok(p) => p,
            Err(_) => panic!("write_event_script a échoué"),
        };
        let content = std::fs::read_to_string(&p).unwrap();
        assert!(content.contains("http://127.0.0.1:3999/api/spotify/event"));
        assert!(content.contains("PLAYER_EVENT"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    const TOKEN: &str = "owner-token-991";

    /// A server with an access token, on 127.0.0.1.
    async fn server(tag: &str) -> (u16, AppState) {
        let root = std::env::temp_dir().join(format!("auris-ev991-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let sources = Arc::new(auris_sources::SourcesManager::new(vec![]).unwrap());
        let library =
            Arc::new(auris_library::Library::open(&root.join("db"), sources.clone()).unwrap());
        let engine = auris_player::PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(auris_updater::Updater::new(Default::default()));
        let state = AppState::new(engine, library, sources, updater, root);
        state.settings.write().unwrap().system.access_token = Some(TOKEN.into());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = crate::router(state.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (port, state)
    }

    /// Runs the script the way librespot does.
    async fn run_script(script: &Path, key: &str) {
        let mut cmd = if cfg!(windows) {
            tokio::process::Command::new(script)
        } else {
            let mut sh = tokio::process::Command::new("sh");
            sh.arg(script);
            sh
        };
        cmd.env("PLAYER_EVENT", "playing")
            .env("TRACK_ID", "track991")
            .env("POSITION_MS", "1234")
            .env(EVENT_KEY_ENV, key);
        assert!(cmd.status().await.unwrap().success());
    }

    #[tokio::test]
    async fn the_script_gets_through_with_a_token_set_991() {
        let (port, state) = server("script").await;
        let script = write_event_script(&state.data_dir, port).ok().unwrap();
        run_script(&script, "wrong-key").await;
        assert_eq!(state.spotify.status().last_event, None, "wrong key");

        let key = state.spotify.event_key.clone();
        run_script(&script, &key).await;
        let st = state.spotify.status();
        assert_eq!(st.last_event.as_deref(), Some("playing"));
        assert_eq!(st.track_id.as_deref(), Some("track991"));
        assert_eq!(st.position_ms.as_deref(), Some("1234"));

        // neither secret is in the file, nor on the command line of curl
        let content = std::fs::read_to_string(&script).unwrap();
        assert!(!content.contains(TOKEN) && !content.contains(&key));
        let (_, curl) = content.split_once("| curl ").unwrap();
        assert!(!curl.contains(EVENT_KEY_ENV));
        // cmd.exe would write the value of %…% in the command line of the pipe
        assert!(!content.contains(&format!("%{EVENT_KEY_ENV}%")));
    }

    /// The whole chain: `start` gives the key to librespot, its script sends it.
    #[tokio::test]
    async fn librespot_gets_the_key_from_start_991() {
        let (port, mut state) = server("start").await;
        let bin = state.data_dir.join("librespot.cmd");
        // answers --version, and otherwise reports one event and ends
        let stand_in = if cfg!(windows) {
            "@echo off\r\nif \"%~1\"==\"--version\" (echo librespot 0.6.0& exit /b 0)\r\n\
             set PLAYER_EVENT=playing\r\ncall \"%~dp0auris-spotify-event.cmd\"\r\n"
        } else {
            "#!/bin/sh\n[ \"$1\" = --version ] && echo librespot 0.6.0 && exit 0\n\
             PLAYER_EVENT=playing exec \"$(dirname \"$0\")/auris-spotify-event.sh\"\n"
        };
        std::fs::write(&bin, stand_in).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        *state.bound_addr.write().unwrap() = Some(([127, 0, 0, 1], port).into());
        state.sources = Arc::new(
            auris_sources::SourcesManager::new(vec![super::super::tests::spotify_source(true)])
                .unwrap(),
        );
        // the server keeps its own hub: same key, only the program differs
        let served = state.spotify.clone();
        let key = served.event_key.clone();
        state.spotify = Arc::new(super::super::SpotHub {
            inner: Default::default(),
            bin: bin.to_string_lossy().into_owned(),
            event_key: key.clone(),
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        // on Linux a file just written can be "busy" while another test forks
        let started = loop {
            match state.spotify.start(&state).await {
                Ok(st) => break st,
                Err(e) => assert!(std::time::Instant::now() < deadline, "{}", e.0),
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        };
        let args = started.log.join("\n");
        assert!(args.contains("--onevent") && !args.contains(&key), "{args}");
        // the password saved in the source stays out of the command line too
        assert!(
            !args.contains("--password") && !args.contains("secret"),
            "{args}"
        );
        while served.status().last_event.as_deref() != Some("playing") {
            let log = state.spotify.status().log;
            assert!(std::time::Instant::now() < deadline, "no event: {log:?}");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    #[tokio::test]
    async fn the_event_key_opens_its_route_only_991() {
        let (port, state) = server("key").await;
        let key = state.spotify.event_key.clone();
        let call = async |method: reqwest::Method, path: &str, key: Option<&str>| {
            let mut req = reqwest::Client::new()
                .request(method, format!("http://127.0.0.1:{port}{path}"))
                .json(&serde_json::json!({ "event": "playing" }));
            if let Some(key) = key {
                req = req.header(EVENT_KEY_HEADER, key);
            }
            req.send().await.unwrap().status().as_u16()
        };
        use reqwest::Method;
        let event = "/api/spotify/event";
        assert_eq!(call(Method::POST, event, None).await, 401);
        assert_eq!(call(Method::POST, event, Some("")).await, 401);
        assert_eq!(call(Method::POST, event, Some("wrong")).await, 401);
        for (method, path) in [
            (Method::GET, "/api/state"),
            (Method::GET, "/api/spotify/status"),
            (Method::POST, "/api/spotify/stop"),
            (Method::GET, "/api/multiroom/clock"),
            (Method::POST, "/api/multiroom/receive"),
        ] {
            assert_eq!(call(method, path, Some(&key)).await, 401, "{path}");
        }
        assert_eq!(state.spotify.status().last_event, None);
        assert_eq!(call(Method::POST, event, Some(&key)).await, 200);
    }

    #[test]
    fn the_event_key_changes_at_each_start_991() {
        let (a, b) = (super::super::SpotHub::new(), super::super::SpotHub::new());
        assert_ne!(a.event_key, b.event_key);
        assert_eq!(a.event_key.len(), 32);
    }
}
