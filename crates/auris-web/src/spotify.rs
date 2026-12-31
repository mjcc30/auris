//! Spotify Connect via librespot (child process) — #24.
//!
//! Auris shows up as a speaker in the Spotify app: the stream is provided by
//! Spotify to the authenticated client (no DRM circumvented). The `librespot`
//! binary is invoked as a child process (not found = feature unavailable
//! but the API answers). It is spawned directly, never through `cmd /C`: the
//! device name is user-set and `cmd.exe` would run `x&calc` (#591).
//!
//! Playback events (`--onevent`) are relayed to
//! `POST /api/spotify/event` by a small script written in the data-dir: on
//! "Playing", the Auris engine is paused to make room for
//! Spotify (both cannot output on the same sound card).

use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::{
    Json, Router,
    extract::State,
    http::HeaderMap,
    routing::{get, post},
};
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use auris_core::{MutexExt, RwLockExt, SpotifySettings};

use crate::{ApiResult, AppState};

mod event;
mod librespot;

use event::{EVENT_KEY_ENV, EVENT_KEY_HEADER, post_event, write_event_script};
use librespot::{build_args, default_backend, device_name, probe_librespot};

const LOG_TAIL: usize = 200;

/// Finds the enabled Spotify Connect source and returns its librespot
/// settings (#737). At most one Spotify source can exist (#737).
fn find_spotify_settings(s: &AppState) -> Option<SpotifySettings> {
    enabled_spotify_settings(&s.sources.list())
}

/// #737: librespot settings of the first enabled Spotify Connect source,
/// `None` when there is none. Shared by the start handler and the boot
/// autostart gate (#24): the gate must read the Sources, not
/// `[settings.spotify]`, which the #737 migration resets.
pub fn enabled_spotify_settings(sources: &[auris_core::Source]) -> Option<SpotifySettings> {
    sources
        .iter()
        .find(|src| src.enabled && matches!(&src.kind, auris_core::SourceKind::Spotify { .. }))
        .and_then(|src| src.spotify_settings())
}

/// State exposed to the UI (polling `GET /api/spotify/status`).
#[derive(Debug, Clone, Serialize)]
pub struct SpotStatus {
    pub available: bool,
    pub version: String,
    pub running: bool,
    pub pid: Option<u32>,
    pub device_name: String,
    pub backend: String,
    pub bitrate: u16,
    pub last_event: Option<String>,
    pub track_id: Option<String>,
    pub position_ms: Option<String>,
    pub log: Vec<String>,
    pub error: Option<String>,
}

impl SpotStatus {
    fn idle(available: bool, version: String) -> Self {
        SpotStatus {
            available,
            version,
            running: false,
            pid: None,
            device_name: String::new(),
            backend: String::new(),
            bitrate: 0,
            last_event: None,
            track_id: None,
            position_ms: None,
            log: Vec::new(),
            error: None,
        }
    }
}

#[derive(Default)]
struct Inner {
    status: Option<SpotStatus>,
    child: Option<Arc<tokio::sync::Mutex<tokio::process::Child>>>,
}

/// Spotify Connect hub (#24).
pub struct SpotHub {
    inner: Mutex<Inner>,
    /// librespot binary name/path (env `AURIS_LIBRESPOT_BIN` or "librespot").
    bin: String,
    /// Opens `POST /api/spotify/event` to the script of librespot when an
    /// access token is set (#991). New at each start of Auris, never written.
    event_key: String,
}

impl SpotHub {
    pub fn new() -> Arc<Self> {
        let bin = std::env::var("AURIS_LIBRESPOT_BIN")
            .ok()
            .filter(|b| !b.trim().is_empty())
            .unwrap_or_else(|| "librespot".to_string());
        Arc::new(SpotHub {
            inner: Mutex::new(Inner::default()),
            bin,
            event_key: uuid::Uuid::new_v4().simple().to_string(),
        })
    }

    /// The request carries the key that only librespot was given.
    pub(crate) fn sent_event(&self, headers: &HeaderMap) -> bool {
        headers
            .get(EVENT_KEY_HEADER)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|key| crate::auth::constant_time_eq(key, &self.event_key))
    }

    pub fn status(&self) -> SpotStatus {
        let inner = self.inner.lock_or_recover();
        match &inner.status {
            Some(s) => s.clone(),
            None => {
                let (ok, ver) = probe_librespot(&self.bin);
                SpotStatus::idle(ok, ver)
            }
        }
    }

    fn with_status<R>(&self, f: impl FnOnce(&mut SpotStatus) -> R) -> R {
        let mut inner = self.inner.lock_or_recover();
        if inner.status.is_none() {
            let (ok, ver) = probe_librespot(&self.bin);
            inner.status = Some(SpotStatus::idle(ok, ver));
        }
        f(inner.status.as_mut().unwrap())
    }

    /// Starts librespot with the Spotify source configuration (#737).
    pub async fn start(self: &Arc<Self>, s: &AppState) -> ApiResult<SpotStatus> {
        {
            let inner = self.inner.lock_or_recover();
            if let Some(st) = &inner.status
                && st.running
            {
                return Ok(st.clone());
            }
        }
        // #737: « no source » and « source disabled » are different situations
        // (find_spotify_settings only returns enabled sources, so the old
        // `if !cfg.enabled` branch was unreachable and mislabeled).
        let cfg = match find_spotify_settings(s) {
            Some(cfg) => cfg,
            None => {
                let disabled = s.sources.list().iter().any(|src| {
                    !src.enabled && matches!(&src.kind, auris_core::SourceKind::Spotify { .. })
                });
                return Err(if disabled {
                    err("Spotify Connect est désactivé (activez la source dans Sources)")
                } else {
                    err(
                        "aucune source Spotify Connect configurée (Sources > Ajouter une source > Spotify)",
                    )
                });
            }
        };
        if cfg.username.trim().is_empty() && cfg.credentials_path.trim().is_empty() {
            return Err(err(
                "renseignez un compte Spotify (identifiants ou credentials.json)",
            ));
        }
        let (avail, version) = probe_librespot(&self.bin);
        if !avail {
            return Err(err(format!(
                "librespot introuvable (`{}`) — installez-le ou définissez AURIS_LIBRESPOT_BIN",
                self.bin
            )));
        }
        let port = s
            .bound_addr
            .read_or_recover()
            .map(|a| a.port())
            .unwrap_or(3000);
        let script = write_event_script(&s.data_dir, port)?;
        let fallback_name = s.settings.read_or_recover().system.device_name.clone();
        let args = build_args(&cfg, &s.data_dir, &script, &fallback_name);

        let mut cmd = Command::new(&self.bin);
        cmd.args(&args)
            .env(EVENT_KEY_ENV, &self.event_key)
            // librespot reads its password there too, and stops with one
            .env_remove("LIBRESPOT_PASSWORD")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let child = cmd
            .spawn()
            .map_err(|e| err(format!("spawn librespot: {e}")))?;
        s.engine.set_dac_shared(true);
        let pid = child.id().unwrap_or(0);
        let child = Arc::new(tokio::sync::Mutex::new(child));

        let backend = default_backend(&cfg);
        let device_name = device_name(&cfg, &fallback_name);
        self.with_status(|st| {
            st.available = true;
            st.version = version.clone();
            st.running = true;
            st.pid = Some(pid);
            st.device_name = device_name.clone();
            st.backend = backend.clone();
            st.bitrate = cfg.bitrate;
            st.error = None;
            st.log.clear();
            push_log(&mut st.log, format!("librespot démarré (pid {pid})"));
            push_log(&mut st.log, format!("args: {}", args.join(" ")));
        });
        {
            self.inner.lock_or_recover().child = Some(child.clone());
        }
        let hub = self.clone();
        tokio::spawn(async move {
            hub.read_loop(child).await;
        });
        Ok(self.status())
    }

    /// Stops librespot (kills the process).
    pub async fn stop(&self) -> ApiResult<SpotStatus> {
        let child = { self.inner.lock_or_recover().child.take() };
        if let Some(c) = child {
            let mut c = c.lock().await;
            let _ = c.kill().await;
        }
        self.with_status(|st| {
            if st.running {
                st.running = false;
                st.pid = None;
                st.last_event = Some("stopped".to_string());
                push_log(&mut st.log, "arrêté par l'utilisateur".to_string());
            }
        });
        Ok(self.status())
    }

    /// Reads stdout/stderr, updates the log, detects process exit.
    /// The child mutex is never held during `wait()` (try_wait +
    /// sleep) so that `stop()` can kill the process.
    async fn read_loop(self: &Arc<Self>, child: Arc<tokio::sync::Mutex<tokio::process::Child>>) {
        let streams = {
            let mut c = child.lock().await;
            (c.stdout.take(), c.stderr.take())
        };
        let (out, err) = streams;
        let mut tasks = Vec::new();
        if let Some(s) = out {
            tasks.push(spawn_reader(self.clone(), s));
        }
        if let Some(s) = err {
            tasks.push(spawn_reader(self.clone(), s));
        }
        loop {
            let exited = {
                let mut c = child.lock().await;
                match c.try_wait() {
                    Ok(Some(status)) => Some(status),
                    Ok(None) => None,
                    Err(e) => {
                        self.with_status(|st| {
                            st.running = false;
                            st.error = Some(format!("wait librespot: {e}"));
                        });
                        None
                    }
                }
            };
            match exited {
                Some(status) => {
                    let code = status.code();
                    self.with_status(|st| {
                        st.running = false;
                        st.pid = None;
                        push_log(&mut st.log, format!("librespot terminé (code {code:?})"));
                        if !status.success() {
                            st.error = Some(format!(
                                "librespot s'est arrêté anormalement (code {code:?})"
                            ));
                        }
                    });
                    break;
                }
                None => {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            }
        }
        self.inner.lock_or_recover().child = None;
        for t in tasks {
            let _ = t.await;
        }
    }
}

fn err(msg: impl Into<String>) -> crate::ApiError {
    crate::ApiError(auris_core::AurisError::other(msg.into()))
}

/// Task reading a stream (stdout or stderr) into the log tail.
fn spawn_reader<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    hub: Arc<SpotHub>,
    stream: R,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            hub.with_status(|st| push_log(&mut st.log, line));
        }
    })
}

fn push_log(log: &mut Vec<String>, line: String) {
    log.push(line);
    if log.len() > LOG_TAIL {
        let extra = log.len() - LOG_TAIL;
        log.drain(..extra);
    }
}

// ---------- handlers axum ----------

/// `event` is called by the script of librespot: see [`SpotHub::sent_event`].
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/spotify/status", get(get_status))
        .route("/api/spotify/start", post(post_start))
        .route("/api/spotify/stop", post(post_stop))
        .route("/api/spotify/event", post(post_event))
}

async fn get_status(State(s): State<AppState>) -> Json<SpotStatus> {
    Json(s.spotify.status())
}

async fn post_start(State(s): State<AppState>) -> ApiResult<Json<SpotStatus>> {
    let st = s.spotify.start(&s).await?;
    Ok(Json(st))
}

async fn post_stop(State(s): State<AppState>) -> ApiResult<Json<SpotStatus>> {
    let st = s.spotify.stop().await?;
    s.engine.set_dac_shared(false);
    Ok(Json(st))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn spotify_source(enabled: bool) -> auris_core::Source {
        auris_core::Source {
            id: "spotify".into(),
            name: "Spotify Connect".into(),
            kind: auris_core::SourceKind::Spotify {
                device_name: String::new(),
                username: "user".into(),
                password: "secret".into(),
                credentials_path: String::new(),
                bitrate: 320,
                backend: String::new(),
                alsa_device: "default".into(),
                cache_dir: String::new(),
            },
            enabled,
        }
    }

    // #24/#737: the boot autostart gate reads the Sources (the #737 migration
    // resets [settings.spotify]), so it must open exactly when an enabled
    // Spotify source exists.
    #[test]
    fn gate_autostart_lit_les_sources_737() {
        assert!(enabled_spotify_settings(&[]).is_none());
        // A disabled Spotify source does not open the gate.
        assert!(enabled_spotify_settings(&[spotify_source(false)]).is_none());
        // An enabled one does, with its own configuration.
        let st = enabled_spotify_settings(&[spotify_source(true)]).unwrap();
        assert!(st.enabled);
        assert_eq!(st.username, "user");
        // An enabled non-Spotify source does not open the gate.
        let radio = auris_core::Source {
            id: "r".into(),
            name: "Radio".into(),
            kind: auris_core::SourceKind::Radio {
                url: "http://x".into(),
            },
            enabled: true,
        };
        assert!(enabled_spotify_settings(&[radio]).is_none());
    }

    #[test]
    fn push_log_tail() {
        let mut log = Vec::new();
        for i in 0..250 {
            push_log(&mut log, format!("ligne {i}"));
        }
        assert_eq!(log.len(), LOG_TAIL);
        assert_eq!(log[0], "ligne 50");
        assert_eq!(log[LOG_TAIL - 1], "ligne 249");
    }
}
