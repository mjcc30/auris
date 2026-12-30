//! Auris web server: REST API + real-time WebSocket + embedded UI (rust-embed).
//!
//! The UI is a Vite build (ui/dist) embedded in the binary: the binary stays
//! self-contained, no separate frontend install is required.

use std::net::SocketAddr;

use axum::{
    Json, Router,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};

use auris_core::{Alarm, AurisError, MutexExt, PlayStatus, RwLockExt, WsEvent};

mod artistinfo;
mod artwork;
mod auth;
pub mod bluetooth;
mod browse_cover;
mod camilla;
pub mod cast;
mod contain;
mod discord;
mod dlna_renderer;
pub mod downloads;
mod export_routes;
pub mod extract;
mod favorite_routes;
mod file_stream;
mod flow;
pub mod fs;
mod lastfm;
mod library_routes;
mod list_body;
mod listenbrainz;
pub mod live;
mod mix;
pub mod mpd;
mod multiroom;
mod network;
pub mod oauth;
mod output_routes;
mod packs;
mod page_routes;
mod play;
mod player_routes;
mod playlist_routes;
mod plugins;
mod podcasts;
mod radios;
pub mod recorder;
mod remote_access;
pub mod ripcd;
mod scrobble_routes;
mod search_routes;
mod settings;
mod share_routes;
pub mod signal_path;
pub mod socketio;
pub mod source_health;
mod source_routes;
pub mod spotify;
mod spotify_links;
mod state;
mod state_feed;
pub mod subsonic;
mod track_info;
mod util;
mod volumio_v1;
mod ytdlp;

pub(crate) use contain::offload_io;
pub(crate) use util::audio_content_type;
use util::strip_ansi;

pub use multiroom::{MultiroomHub, peer_id};
pub use state::{
    AppState, ConfigRestoreSink, DeviceLister, ExtHttpGet, PlayerSink, PowerAction, ServerControl,
    SettingsSink,
};

/// API error -> JSON {"error": ...}.
pub struct ApiError(pub(crate) AurisError);
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let msg = self.0.to_string();
        let status = match self.0 {
            AurisError::DiskFull(_) => StatusCode::INSUFFICIENT_STORAGE,
            AurisError::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::BAD_REQUEST,
        };
        (status, Json(serde_json::json!({ "error": msg }))).into_response()
    }
}
impl From<AurisError> for ApiError {
    fn from(e: AurisError) -> Self {
        ApiError(e)
    }
}
pub(crate) type ApiResult<T> = Result<T, ApiError>;

// ---------- routes ----------

pub fn router(state: AppState) -> Router {
    // Engine events bridge -> socket.io pushState for all clients (#45).
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        let mut events = state.engine.events.subscribe();
        let st = state.clone();
        handle.spawn(async move {
            loop {
                match events.recv().await {
                    Ok(_) => st.socketio.broadcast_state(),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }
    let api = Router::new()
        // Spotify Connect (librespot) — #24
        .route("/api/spotify/status", get(spotify::get_status))
        .route("/api/spotify/start", post(spotify::post_start))
        .route("/api/spotify/stop", post(spotify::post_stop))
        .route("/api/spotify/event", post(spotify::post_event))
        // multiroom / grouping — #23
        .route("/api/multiroom/state", get(multiroom::get_state))
        .route("/api/multiroom/clock", get(multiroom::get_clock))
        .route("/api/multiroom/groups", post(multiroom::post_group))
        .route(
            "/api/multiroom/groups/{id}",
            delete(multiroom::delete_group),
        )
        .route(
            "/api/multiroom/groups/{id}/members",
            post(multiroom::post_member),
        )
        .route("/api/multiroom/play", post(multiroom::post_play))
        .route("/api/multiroom/pause", post(multiroom::post_pause))
        .route("/api/multiroom/stop", post(multiroom::post_stop))
        .route("/api/multiroom/seek", post(multiroom::post_seek))
        .route("/api/multiroom/volume", post(multiroom::post_volume))
        .route("/api/multiroom/receive", post(multiroom::post_receive));

    // Public routes even when an access token is configured (#97):
    // authentication, share links (token in the URL) and the DLNA speaker
    // (UPnP has no standard auth mechanism).
    let public = auth::router()
        .merge(share_routes::public_router())
        .merge(dlna_renderer::router())
        // live PCM stream fetched by the Cast receiver (#28) — public like DLNA
        .merge(cast::public_router());

    // The rest of the API is protected by the access token if configured (#97).
    let protected = Router::new()
        .merge(api)
        // player, queue and audio outputs — #621
        .merge(player_routes::router())
        .merge(output_routes::router())
        // library, search, favorites, playlists and private shares — #622
        .merge(library_routes::router())
        .merge(search_routes::router())
        .merge(favorite_routes::router())
        .merge(playlist_routes::router())
        .merge(share_routes::protected_router())
        // images, lyrics and details of tracks, albums and artists
        .merge(artwork::router())
        .merge(track_info::router())
        .merge(artistinfo::router())
        // sources, browsing and copies — #623
        .merge(source_routes::router())
        .merge(browse_cover::router())
        .merge(fs::router())
        .merge(oauth::router())
        .merge(extract::router())
        .merge(ytdlp::router())
        // ZIP exports and offline downloads (#116)
        .merge(export_routes::router())
        .merge(downloads::router())
        // web radios, their recording "old-school style" (#101) and podcasts (#81)
        .merge(radios::router())
        .merge(recorder::router())
        .merge(podcasts::router())
        // Instant Mix (#105)
        .merge(mix::router())
        // Flow (#120): infinite personal mix that learns from skips
        .merge(flow::router())
        // rip CD (whipper) — #27
        .merge(ripcd::router())
        // Bluetooth output (BlueZ) — #34
        .merge(bluetooth::router())
        // Chromecast (CastV2) output — #28
        .merge(cast::protected_router())
        // Last.fm, ListenBrainz and Discord — #623
        .merge(scrobble_routes::router())
        // UI packs (CSS themes + languages), embedded or community
        .merge(packs::router())
        // community plugins (#8)
        .merge(plugins::router())
        // network interfaces (#44)
        .merge(network::router())
        // socket.io compatibility (Volumio mobile clients) — #45
        .merge(socketio::router())
        // websocket
        .merge(live::router())
        // settings and system — #620
        .merge(settings::router())
        // Volumio-style v1 REST compatibility (third-party clients) — #76
        .merge(volumio_v1::router())
        // Roon-style "Signal Path" chain — #77
        .merge(signal_path::router())
        // CamillaDSP bridge (status + profile) — #82
        .merge(camilla::router())
        // Spotify links played from the other sources — #582
        .merge(spotify_links::router())
        // Tailscale remote access state (read-only) — #850
        .merge(remote_access::router())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));

    Router::new()
        .merge(public)
        .merge(protected)
        // Subsonic has its own auth (u/t/salt, Navidrome style)
        .merge(subsonic::router())
        // the web page and its files — #623
        .merge(page_routes::router())
        // port 80 of the Tailscale name leads to HTTPS, before any auth — #940
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            remote_access::https_redirect,
        ))
        // Serve yes, Funnel no: before any auth — #850
        .layer(axum::middleware::from_fn(remote_access::funnel_guard))
        // a panic in any of the above answers 500: outermost layer — #1129
        .layer(axum::middleware::from_fn(contain::request))
        .with_state(state)
}

pub async fn serve(state: AppState, addr: SocketAddr) -> anyhow::Result<()> {
    let app = router(state.clone());
    // SSDP announcement of the DLNA speaker (#35) — dedicated thread, never blocks
    {
        let ip = if addr.ip().is_unspecified() {
            dlna_renderer::local_ip()
        } else {
            addr.ip().to_string()
        };
        let base = format!("http://{ip}:{}", addr.port());
        dlna_renderer::spawn_announcer(state.clone(), base);
    }
    // Chromecast mDNS discovery loop (#28) — gated on settings.cast.enabled
    // inside the loop (hot-reloadable), one scan every 30 s + on demand.
    {
        let st = state.clone();
        tokio::spawn(async move {
            st.cast.clone().discovery_loop(st.settings.clone()).await;
        });
    }
    // clone for the multiroom beacon, started after the bind (see below)
    let state_mr = state.clone();
    // background task: playback history (#69) — records each track that starts
    // (consecutive dedup handled by Library::record_play).
    {
        let mut events = state.engine.events.subscribe();
        let library = state.library.clone();
        tokio::spawn(async move {
            let mut last: Option<String> = None;
            loop {
                match events.recv().await {
                    Ok(WsEvent::State(st)) => {
                        let cur = st.current.as_ref().map(|t| t.id.clone());
                        if cur != last {
                            if let Some(id) = &cur
                                && let Err(e) = library.record_play(id)
                                // said once in the log, by the library
                                && !matches!(e, AurisError::DiskFull(_))
                            {
                                tracing::warn!("historique: {e}");
                            }
                            last = cur;
                        }
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }
    // background task: Last.fm scrobble + now-playing (#26)
    lastfm::spawn_scrobbler(state.clone());
    // background task: offline downloads (#116)
    downloads::spawn_worker(state.clone(), state.downloads.clone());
    // background task: Discord Rich Presence (#115)
    discord::spawn_rp(state.clone());
    // background task: sleep timer + alarm (check 1x/s)
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let now = chrono::Utc::now().timestamp();
            let offset = chrono::Local::now().offset().local_minus_utc();
            let (sleep, wake) = {
                let r = state.settings.read_or_recover();
                (r.playback.sleep_timer, r.playback.wake_time.clone())
            };
            let events = {
                let mut a = state.alarms.lock_or_recover();
                auris_core::tick(now, offset, sleep, wake.as_deref(), &mut a)
            };
            for ev in events {
                match ev {
                    Alarm::Sleep => {
                        tracing::info!("minuterie de sommeil expirée: pause");
                        state.engine.pause();
                        let _ = state.engine.events.send(WsEvent::message(
                            "alarm",
                            "Minuterie de sommeil terminée : lecture en pause",
                        ));
                    }
                    Alarm::Wake => {
                        tracing::info!(
                            "réveil {}: relance de la lecture",
                            wake.as_deref().unwrap_or("")
                        );
                        let st = state.engine.state();
                        match st.status {
                            PlayStatus::Paused => state.engine.resume(),
                            PlayStatus::Stopped if !st.queue.is_empty() => {
                                let idx = st.queue_index.unwrap_or(0).min(st.queue.len() - 1);
                                state.engine.play_queue(st.queue.to_vec(), idx);
                            }
                            _ => {}
                        }
                        let _ = state
                            .engine
                            .events
                            .send(WsEvent::message("alarm", "Réveil : lecture relancée"));
                    }
                }
            }
        }
    });
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let bound = listener.local_addr().unwrap_or(addr);
    *state_mr.bound_addr.write_or_recover() = Some(bound);
    // multicast beacon for multiroom peer discovery (#23) — after the
    // bind, to announce the right base URL
    multiroom::spawn_beacon(state_mr.clone());
    remote_access::spawn_redirect_sync(state_mr);
    tracing::info!("interface web: http://{addr}");
    // the peer address is what the control routes decide on — #896
    let app = app.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_full_disk_answers_507_with_its_message_956() {
        let answer = |e| async {
            let r = ApiError(e).into_response();
            let status = r.status();
            let body = axum::body::to_bytes(r.into_body(), 1000).await.unwrap();
            (status, String::from_utf8(body.to_vec()).unwrap())
        };
        assert_eq!(
            answer(AurisError::DiskFull("Free some space.".into())).await,
            (
                StatusCode::INSUFFICIENT_STORAGE,
                r#"{"error":"Free some space."}"#.to_string()
            )
        );
        let (status, _) = answer(AurisError::Storage("x".into())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
