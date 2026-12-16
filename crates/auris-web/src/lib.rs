//! Auris web server: REST API + real-time WebSocket + embedded UI (rust-embed).
//!
//! The UI is a Vite build (ui/dist) embedded in the binary: the binary stays
//! self-contained, no separate frontend install is required.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State, WebSocketUpgrade},
    http::{StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use futures_util::{SinkExt, StreamExt};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};

use auris_core::{
    Alarm, AlarmState, AurisError, BrowseEntry, FavKind, Favorites, HistoryEntry, LibraryStats,
    ModulesSettings, OutputMode, PinKind, Pins, PlayStatus, Playlist, RadioEntry, RepeatMode,
    SearchGroup, SearchResults, Settings, ShareKind, ShareLink, SmartRules, Source, SourceHealth,
    Track, WsEvent, ZipWriter, lyrics, read_zip, search_semantic,
};
use auris_library::Library;
use auris_player::{
    AudioOutput, PlayerEngine, TrackMeta, probe_meta_with_path, wasapi_dop, wasapi_exclusive,
};
use auris_sources::{SourcesManager, UriRef, discover_removable, resolve_uri};
use auris_updater::Updater;

mod artistinfo;
mod artwork;
mod auth;
pub mod bluetooth;
mod camilla;
pub mod cast;
mod discord;
mod dlna_renderer;
pub mod downloads;
pub mod extract;
mod flow;
pub mod fs;
mod lastfm;
mod listenbrainz;
mod mix;
pub mod mpd;
mod multiroom;
mod network;
pub mod oauth;
mod packs;
mod plugins;
mod podcasts;
mod radios;
pub mod recorder;
pub mod ripcd;
pub mod signal_path;
pub mod socketio;
pub mod source_health;
pub mod spotify;
pub mod subsonic;
mod util;
mod volumio_v1;
mod ytdlp;

pub(crate) use util::audio_content_type;
use util::{content_type_for_image, html_escape, strip_ansi, urlencode, zip_download_name};

pub use multiroom::{MultiroomHub, peer_id};

#[derive(RustEmbed)]
#[folder = "../../ui/dist/"]
struct UiAssets;

/// Settings persistence sink (config.toml).
pub type SettingsSink = Arc<dyn Fn(&Settings) + Send + Sync>;

/// Audio output persistence sink (DAC + mode) in config.toml.
pub type PlayerSink = Arc<dyn Fn(Option<String>, OutputMode) + Send + Sync>;

/// Lists available audio devices (injectable for tests).
pub type DeviceLister = Arc<dyn Fn() -> Vec<auris_core::AudioDeviceInfo> + Send + Sync>;

/// External HTTP GET (lrclib.net, Wikipedia), injectable for tests.
/// Returns the response body, or None if the request failed.
pub type ExtHttpGet = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Shared web application state.
#[derive(Clone)]
pub struct AppState {
    pub engine: Arc<PlayerEngine>,
    pub library: Arc<Library>,
    pub sources: Arc<SourcesManager>,
    pub updater: Arc<Updater>,
    pub started_at: i64,
    /// Called after each source change (add/remove/toggle)
    /// to persist the config. `None` = no persistence (tests).
    pub sources_sink: Option<Arc<dyn Fn(Vec<Source>) + Send + Sync>>,
    /// Current settings (Settings menu, Volumio Nova style).
    pub settings: Arc<RwLock<Settings>>,
    /// Persists settings to config.toml. `None` = no persistence (tests).
    pub settings_sink: Option<SettingsSink>,
    /// Persists the chosen audio device + output mode (config.toml).
    /// `None` = no persistence (tests).
    pub player_sink: Option<PlayerSink>,
    /// Persists the WASAPI exclusive bit-perfect mode (config.toml `audio_exclusive`).
    /// `None` = no persistence (tests).
    pub exclusive_sink: Option<Arc<dyn Fn(bool) + Send + Sync>>,
    /// Persists the update channel (config.toml `update_channel`). `None` = no persistence (tests).
    pub channel_sink: Option<Arc<dyn Fn(String) + Send + Sync>>,
    /// Lists audio devices (default `AudioOutput::devices`).
    pub device_lister: Option<DeviceLister>,
    /// External HTTP GET (lrclib lyrics, Wikipedia bio). `None` = real reqwest.
    pub ext_http: Option<ExtHttpGet>,
    /// Data directory (storage, logs, factory reset).
    pub data_dir: PathBuf,
    /// Allows restart/shutdown from the UI (config `power_control`).
    pub power_control: bool,
    /// Executes a power action. `None` = real system command.
    pub power_ops: Option<Arc<dyn Fn(PowerAction) + Send + Sync>>,
    /// Log file if file logging is active.
    pub log_path: Option<PathBuf>,
    /// Sleep timer / alarm state (tick 1x/s in `serve`).
    pub alarms: Arc<Mutex<AlarmState>>,
    /// MusicBrainz cache (recording entry per track) — #26, built on the fly.
    pub mb_cache: Arc<Mutex<Option<Arc<lastfm::MbCache>>>>,
    /// Address actually bound by `serve` (set at startup) —
    /// used as fallback for the base URL announced in SSDP/DLNA (#35).
    pub bound_addr: Arc<RwLock<Option<SocketAddr>>>,
    /// Multiroom: discovered peers (multicast beacon) + persisted groups (#23).
    pub multiroom: Arc<multiroom::MultiroomHub>,
    /// Community plugin host (#8 — docs/PLUGIN_SYSTEM.md).
    pub plugins: Arc<auris_plugins::PluginHost>,
    /// Injectable HTTP fetch for the plugin catalog (#154). `None` = real reqwest.
    pub plugin_fetch: Option<auris_plugins::catalog::HttpFetch>,
    /// Injectable HTTP fetch for the theme catalog (#155). `None` = real reqwest.
    pub theme_fetch: Option<auris_plugins::catalog::HttpFetch>,
    /// socket.io hub (Engine.IO v3) for Volumio mobile clients (#45).
    pub socketio: Arc<socketio::SocketIoHub>,
    /// Rip CD via whipper (#27).
    pub ripcd: Arc<ripcd::RipCdHub>,
    /// Recording of web radios "old-school style" (#101).
    pub recorder: Arc<recorder::RecorderHub>,
    pub downloads: Arc<downloads::DownloadsHub>,
    /// Latest source health probes (#117).
    pub health: Arc<source_health::HealthHub>,
    /// Active Flow state (#120): infinite queue + local taste profile.
    pub flow: Arc<flow::FlowHub>,
    /// Spotify Connect via librespot (#24).
    pub spotify: Arc<spotify::SpotHub>,
    /// Bluetooth output (BlueZ bluetoothctl on Linux) — #34.
    pub bt: Arc<bluetooth::BluetoothHub>,
    /// Chromecast (CastV2) output: mDNS discovery + live PCM stream — #28.
    pub cast: Arc<cast::CastHub>,
    /// Pending OAuth redirect flows for account-based sources (#290/#289).
    pub oauth: Arc<oauth::OAuthHub>,
    /// ZIP archive extraction progress (#152).
    pub extract: Arc<extract::ExtractHub>,
    /// Login sessions (id -> expiration) for the optional access token (#97).
    pub sessions: Arc<RwLock<HashMap<String, i64>>>,
}

#[derive(Serialize)]
struct StreamCacheStatus {
    enabled: bool,
    bytes: u64,
    files: usize,
    quota_bytes: u64,
}

fn stream_cache_status(s: &AppState) -> ApiResult<Json<StreamCacheStatus>> {
    let (bytes, files, quota_bytes) = s.sources.stream_cache_info()?;
    let enabled = s.sources.stream_cache_enabled();
    Ok(Json(StreamCacheStatus {
        enabled,
        bytes,
        files,
        quota_bytes,
    }))
}

async fn get_stream_cache(State(s): State<AppState>) -> ApiResult<Json<StreamCacheStatus>> {
    stream_cache_status(&s)
}

async fn delete_stream_cache(State(s): State<AppState>) -> ApiResult<Json<StreamCacheStatus>> {
    s.sources.clear_stream_cache()?;
    stream_cache_status(&s)
}

/// Power action (restart / shut down the host machine).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Reboot,
    Shutdown,
}

impl AppState {
    /// Builds a state with default settings and no persistence.
    pub fn new(
        engine: Arc<PlayerEngine>,
        library: Arc<Library>,
        sources: Arc<SourcesManager>,
        updater: Arc<Updater>,
        data_dir: PathBuf,
    ) -> Self {
        let settings = Settings::default();
        sources.set_stream_cache_enabled(settings.playback.stream_cache_enabled);
        AppState {
            engine: engine.clone(),
            library,
            sources,
            updater,
            started_at: chrono::Utc::now().timestamp(),
            sources_sink: None,
            settings: Arc::new(RwLock::new(settings)),
            settings_sink: None,
            player_sink: None,
            exclusive_sink: None,
            channel_sink: None,
            device_lister: None,
            ext_http: None,
            multiroom: Arc::new(multiroom::MultiroomHub::new(
                data_dir.clone(),
                multiroom::peer_id(&data_dir),
            )),
            plugins: Arc::new(auris_plugins::PluginHost::new(&data_dir)),
            plugin_fetch: None,
            theme_fetch: None,
            socketio: socketio::SocketIoHub::new(),
            ripcd: ripcd::RipCdHub::new(),
            recorder: recorder::RecorderHub::new(),
            downloads: Arc::new(downloads::DownloadsHub::new(&data_dir)),
            health: Arc::new(source_health::HealthHub::new(&data_dir)),
            flow: Arc::new(Mutex::new(None)),
            spotify: spotify::SpotHub::new(),
            bt: bluetooth::BluetoothHub::new(),
            cast: Arc::new(cast::CastHub::new(engine)),
            oauth: oauth::OAuthHub::new(),
            extract: Arc::new(extract::ExtractHub::default()),
            sessions: Arc::new(RwLock::new(HashMap::new())),
            data_dir,
            power_control: false,
            power_ops: None,
            log_path: None,
            alarms: Arc::new(Mutex::new(AlarmState::default())),
            mb_cache: Arc::new(Mutex::new(None)),
            bound_addr: Arc::new(RwLock::new(None)),
        }
    }

    fn persist_sources(&self) {
        if let Some(sink) = &self.sources_sink {
            sink(self.sources.list());
        }
    }

    fn persist_settings(&self) {
        if let Some(sink) = &self.settings_sink {
            sink(&self.settings.read().unwrap());
        }
    }

    fn list_devices(&self) -> Vec<auris_core::AudioDeviceInfo> {
        match &self.device_lister {
            Some(l) => l(),
            None => AudioOutput::devices(),
        }
    }

    fn persist_player(&self, device: Option<String>, mode: OutputMode) {
        if let Some(sink) = &self.player_sink {
            sink(device, mode);
        }
    }
}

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
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": msg })),
        )
            .into_response()
    }
}
impl From<AurisError> for ApiError {
    fn from(e: AurisError) -> Self {
        ApiError(e)
    }
}
pub(crate) type ApiResult<T> = Result<T, ApiError>;

/// Runs a blocking IO operation (disk/network listing of sources,
/// embedded cover probe...) on tokio's blocking thread pool
/// instead of an async worker: the web UI stays responsive while browsing
/// folders, even on a slow SMB source.
pub(crate) async fn offload_io<T, F>(f: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> auris_core::Result<T> + Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(r) => r.map_err(ApiError::from),
        Err(e) => Err(ApiError(auris_core::AurisError::other(format!(
            "tâche d'IO interrompue: {e}"
        )))),
    }
}

// ---------- payloads ----------

#[derive(Deserialize)]
struct PlayBody {
    uri: Option<String>,
    track_id: Option<String>,
    queue: Option<Vec<Track>>,
    index: Option<usize>,
    /// Display name sent by the UI (#145) — otherwise fallback to the URI segment.
    title: Option<String>,
}

#[derive(Deserialize)]
struct SeekBody {
    secs: f64,
}

#[derive(Deserialize)]
struct VolumeBody {
    volume: u8,
}

#[derive(Deserialize)]
struct MuteBody {
    muted: bool,
}

#[derive(Deserialize)]
struct RepeatBody {
    mode: RepeatMode,
}

#[derive(Deserialize)]
struct ShuffleBody {
    enabled: bool,
}

#[derive(Deserialize)]
struct ScanBody {
    source_id: Option<String>,
}

#[derive(Deserialize)]
struct DeviceBody {
    name: Option<String>,
}

#[derive(Deserialize)]
struct BrowseQuery {
    uri: String,
}

#[derive(Deserialize)]
struct CopyBody {
    /// URI of the file or folder to copy: `src://<id>/<path>`.
    from: String,
    /// Destination folder URI: `src://<id>/<path>`.
    to: String,
}

#[derive(Deserialize)]
struct ExportQuery {
    uri: String,
    name: Option<String>,
}

#[derive(Deserialize)]
struct PlaylistBody {
    name: String,
    /// If absent: the current queue is saved.
    track_ids: Option<Vec<String>>,
    /// If set: the playlist is created from this URI (file or
    /// folder, browsed recursively) — used from Browse.
    uri: Option<String>,
    /// If set: smart playlist (#98) — the list is evaluated dynamically
    /// against the library on each playback.
    rules: Option<SmartRules>,
}

#[derive(Deserialize)]
struct PlaylistPatchBody {
    name: Option<String>,
    /// `Some(Some(r))` = rules, `Some(None)` = back to static, absent = unchanged.
    rules: Option<Option<SmartRules>>,
    /// Reordering (#106): new track order (static list only).
    track_ids: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct ToggleBody {
    enabled: bool,
}

/// Display title of a track added by URI (#145): the `title` sent by
/// the UI (name of the "Browse" entry, e.g. "Adele — Skyfall" for a
/// Deezer source) when present, otherwise fallback to the last URI segment.
fn display_title(uri: &str, title: &Option<String>) -> String {
    if let Some(s) = title.as_deref().map(str::trim)
        && !s.is_empty()
    {
        return s.to_string();
    }
    uri.rsplit('/')
        .next()
        .unwrap_or(uri)
        .split(['?', '#'])
        .next()
        .unwrap_or(uri)
        .to_string()
}

#[derive(Deserialize)]
struct QueueAddBody {
    uri: String,
    /// Display name sent by the UI (#145).
    title: Option<String>,
}

/// Reorder the queue (#432): move the item at `from` to position `to`.
#[derive(Deserialize)]
struct QueueMoveBody {
    from: usize,
    to: usize,
}

#[derive(Serialize)]
struct SystemInfo {
    name: &'static str,
    version: &'static str,
    /// Build stamp (#192): `git describe --tags --always --dirty` at
    /// compile time (e.g. "v0.8.0-12-g970d363" or "970d363-dirty").
    git: &'static str,
    /// Build date of the binary, format "2026-11-30 21:05 UTC".
    build_time: String,
    os: &'static str,
    arch: &'static str,
    target: String,
    uptime_secs: i64,
    track_count: usize,
    source_count: usize,
    audio_device: Option<String>,
}

/// Build date formatted from the timestamp embedded by build.rs (#192).
fn build_time_string() -> String {
    let secs: i64 = env!("AURIS_BUILD_UNIX").parse().unwrap_or(0);
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_else(|| "inconnue".into())
}

// ---------- routes ----------

pub fn router(state: AppState) -> Router {
    // Engine events bridge -> socket.io pushState for all clients (#45).
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        let mut events = state.engine.events.subscribe();
        let st = state.clone();
        handle.spawn(async move {
            loop {
                match events.recv().await {
                    Ok(_) => socketio::broadcast_state(&st),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }
    let api = Router::new()
        // socket.io compatibility (Volumio mobile clients) — #45
        .route(
            "/socket.io/",
            get(socketio::socketio_get).post(socketio::socketio_post),
        )
        // player
        .route("/api/state", get(get_state))
        .route("/api/player/play", post(post_play))
        .route(
            "/api/player/pause",
            post(|State(s): State<AppState>| async move {
                s.engine.pause();
                Json(s.engine.state())
            }),
        )
        .route(
            "/api/player/resume",
            post(|State(s): State<AppState>| async move {
                s.engine.resume();
                Json(s.engine.state())
            }),
        )
        .route(
            "/api/player/stop",
            post(|State(s): State<AppState>| async move {
                s.engine.stop();
                Json(s.engine.state())
            }),
        )
        .route(
            "/api/player/next",
            post(|State(s): State<AppState>| async move {
                // Flow #120: a manual "next" before 90% of the track = penalized skip.
                flow::record_manual_skip(&s);
                s.engine.next();
                Json(s.engine.state())
            }),
        )
        .route(
            "/api/player/prev",
            post(|State(s): State<AppState>| async move {
                s.engine.prev();
                Json(s.engine.state())
            }),
        )
        .route("/api/player/seek", post(post_seek))
        .route("/api/player/volume", post(post_volume))
        .route("/api/player/mute", post(post_mute))
        .route("/api/player/repeat", post(post_repeat))
        .route("/api/player/shuffle", post(post_shuffle))
        // queue
        .route("/api/queue", get(get_queue).post(post_queue))
        .route("/api/queue/add", post(post_queue_add))
        .route("/api/queue/add-next", post(post_queue_add_next))
        .route("/api/queue/append", post(post_queue_append))
        .route("/api/queue/move", post(post_queue_move))
        .route(
            "/api/queue/clear",
            post(|State(s): State<AppState>| async move {
                s.engine.clear_queue();
                Json(s.engine.state())
            }),
        )
        .route("/api/queue/{index}", delete(delete_queue_item))
        // library
        .route("/api/library/tracks", get(get_tracks))
        .route("/api/library/tracks/page", get(get_tracks_page))
        .route("/api/library/tracks/{id}", get(get_track))
        .route("/api/library/facets", get(get_facets))
        .route("/api/library/stats", get(get_library_stats))
        .route("/api/library/history", get(get_history))
        .route("/api/library/loudness/scan", post(post_loudness_scan))
        .route("/api/library/loudness/{id}", get(get_loudness))
        .route("/api/favorites", get(get_favorites))
        .route("/api/favorites/toggle", post(post_favorite_toggle))
        .route("/api/favorites/resolved", get(get_favorites_resolved))
        .route("/api/pins", get(get_pins))
        .route("/api/pins/toggle", post(post_pin_toggle))
        .route("/api/pins/resolved", get(get_pins_resolved))
        .route("/api/library/albums", get(get_albums))
        .route("/api/library/albums/{id}", get(get_album))
        .route("/api/library/artists", get(get_artists))
        .route("/api/library/artists/{id}", get(get_artist))
        .route("/api/library/search", get(get_search))
        .route("/api/library/cover/{track_id}", get(get_cover))
        .route(
            "/api/library/artist_image/{artist_id}",
            get(artwork::get_artist_image),
        )
        .route(
            "/api/artist_image/name/{name}",
            get(artwork::get_artist_image_by_name),
        )
        .route(
            "/api/library/album_image/{album_id}",
            get(artwork::get_album_image),
        )
        .route("/api/lyrics/{track_id}", get(get_lyrics))
        // alias explicitly named in ticket #102
        .route("/api/track_lyrics/{track_id}", get(get_lyrics))
        .route(
            "/api/library/artist_info/{artist_id}",
            get(artistinfo::get_artist_info),
        )
        .route("/api/infos/{track_id}", get(get_infos))
        .route("/api/library/scan", post(post_scan))
        .route("/api/library/scan/status", get(get_scan_status))
        // sources
        .route("/api/sources", get(get_sources).post(post_source))
        .route(
            "/api/sources/{id}",
            delete(delete_source).patch(patch_source).put(put_source),
        )
        .route("/api/sources/health", get(get_source_health))
        .route("/api/sources/{id}/probe", post(probe_source))
        .route("/api/sources/{id}/test-playback", post(test_playback))
        .route("/api/sources/{id}/move", post(move_source))
        .route("/api/sources/{id}/oauth/start", post(oauth::start_oauth))
        .route("/api/sources/{id}/extract", post(extract::post_extract)) // #152 ZIP extract
        .route(
            "/api/sources/{id}/extract/status",
            get(extract::get_extract_status),
        )
        .route("/api/sources/{id}/oauth/status", get(oauth::oauth_status))
        .route("/api/sources/{id}/oauth/logout", post(oauth::oauth_logout))
        .route("/api/sources/{id}/oauth/token", post(oauth::save_token))
        .route("/api/browse", get(get_browse))
        .route("/api/fs/browse", get(fs::get_fs_browse)) // #151 host folder picker
        .route("/api/browse/tree", get(get_browse_tree))
        .route("/api/browse/cover", get(get_browse_cover))
        .route("/api/browse/file", delete(recorder::delete_local_file))
        // web radios
        .route(
            "/api/radios",
            get(radios::get_radios).post(radios::post_radio),
        )
        .route("/api/radios/dir/genres", get(radios::get_dir_genres))
        .route("/api/radios/dir/countries", get(radios::get_dir_countries))
        .route("/api/radios/dir/stations", get(radios::get_dir_stations))
        .route("/api/radios/selection", get(radios::get_selection))
        .route("/api/radios/artist", get(radios::get_artist_radio))
        .route("/api/radios/artist-radio", post(radios::post_artist_radio))
        // Instant Mix (#105)
        .route("/api/mix", post(mix::post_mix))
        // Flow (#120): infinite personal mix that learns from skips
        .route("/api/flow", get(flow::get_flow).post(flow::post_flow))
        .route("/api/flow/stop", post(flow::post_flow_stop))
        .route("/api/flow/refresh", post(flow::post_flow_refresh))
        .route("/api/radios/play-url", post(radios::post_play_url))
        // podcasts (#81)
        .route("/api/podcasts", get(podcasts::get_podcasts))
        .route("/api/podcasts/feed", get(podcasts::get_feed))
        .route(
            "/api/podcasts/subscriptions",
            get(podcasts::get_subscriptions),
        )
        .route("/api/podcasts/subscribe", post(podcasts::post_subscribe))
        .route(
            "/api/podcasts/subscriptions/{id}",
            delete(podcasts::delete_subscription),
        )
        .route("/api/podcasts/play", post(podcasts::post_play))
        // rip CD (whipper) — #27
        .route("/api/ripcd/status", get(ripcd::get_status))
        .route("/api/ripcd/info", post(ripcd::post_info))
        .route("/api/ripcd/rip", post(ripcd::post_rip))
        .route("/api/ripcd/stop", post(ripcd::post_stop))
        .route("/api/ripcd/eject", post(ripcd::post_eject))
        // Spotify Connect (librespot) — #24
        .route("/api/spotify/status", get(spotify::get_status))
        .route("/api/spotify/start", post(spotify::post_start))
        .route("/api/spotify/stop", post(spotify::post_stop))
        .route("/api/spotify/event", post(spotify::post_event))
        // Bluetooth output (BlueZ) — #34
        .route("/api/bluetooth/status", get(bluetooth::get_status))
        .route("/api/bluetooth/scan", post(bluetooth::post_scan))
        .route("/api/bluetooth/pair", post(bluetooth::post_pair))
        .route("/api/bluetooth/connect", post(bluetooth::post_connect))
        .route(
            "/api/bluetooth/disconnect",
            post(bluetooth::post_disconnect),
        )
        .route("/api/bluetooth/trust", post(bluetooth::post_trust))
        .route("/api/bluetooth/remove", post(bluetooth::post_remove))
        .route("/api/bluetooth/output", post(bluetooth::post_output))
        // Chromecast (CastV2) output — #28
        .route("/api/cast/devices", get(cast::get_devices))
        .route("/api/cast/scan", post(cast::post_scan))
        .route("/api/cast/add", post(cast::post_add))
        .route("/api/cast/connect", post(cast::post_connect))
        .route("/api/cast/disconnect", post(cast::post_disconnect))
        .route("/api/cast/output", post(cast::post_output))
        .route("/api/cast/stop", post(cast::post_stop))
        .route("/api/radios/{id}", delete(radios::delete_radio))
        .route("/api/radios/{id}/play", post(radios::post_radio_play))
        // radio recording "old-school style" (#101)
        .route(
            "/api/downloads",
            get(downloads::get_list).post(downloads::post_enqueue),
        )
        .route("/api/downloads/{id}", delete(downloads::delete_job))
        .route("/api/downloads/{id}/action", post(downloads::post_action))
        .route("/api/radio/record/status", get(recorder::get_status))
        .route("/api/radio/record/start", post(recorder::post_start))
        .route("/api/radio/record/stop", post(recorder::post_stop))
        .route("/api/radio/record/file", delete(recorder::delete_file))
        // UI packs (CSS themes + languages), embedded or community
        .route("/api/packs", get(packs::get_packs))
        .route(
            "/api/packs/theme/{file}",
            get(packs::get_theme_css)
                .post(packs::post_theme)
                .delete(packs::delete_theme),
        )
        .route(
            "/api/packs/locale/{file}",
            get(packs::get_locale_json)
                .post(packs::post_locale)
                .delete(packs::delete_locale),
        )
        .route("/api/packs/theme-asset/{file}", get(packs::get_theme_asset))
        // community theme catalog (#155)
        .route("/api/themes/catalog", get(packs::get_theme_catalog))
        .route(
            "/api/themes/{id}/install-from-catalog",
            post(packs::post_install_theme_from_catalog),
        )
        .route("/api/upnp/discover", get(get_upnp_discover))
        .route("/api/usb/devices", get(get_usb_devices))
        // import / export
        .route("/api/transfer/copy", post(post_copy))
        .route("/api/export", get(get_export))
        .route("/api/library/albums/{id}/export", get(get_album_export))
        // playlists
        .route("/api/playlists", get(get_playlists).post(post_playlist))
        .route(
            "/api/playlists/{id}",
            get(get_playlist)
                .delete(delete_playlist)
                .patch(patch_playlist),
        )
        .route("/api/playlists/{id}/play", post(post_playlist_play))
        .route("/api/playlists/{id}/add", post(post_playlist_add))
        // audio
        .route("/api/audio/devices", get(get_devices))
        // audio inputs (line-in #75): available capture devices
        .route("/api/audio/input-devices", get(get_input_devices))
        .route("/api/audio/device", post(post_device))
        .route("/api/audio/dop-status", get(get_dop_status))
        .route("/api/audio/exclusive", post(post_exclusive))
        .route("/api/audio/dop-setup", post(post_dop_setup))
        .route("/api/audio/restart-audio", post(post_restart_audio))
        // system
        .route("/api/system/info", get(get_system_info))
        .route("/api/system/update", get(get_update).post(post_update))
        .route("/api/system/update/channel", post(post_update_channel))
        .route("/api/system/update/restart", post(post_update_restart))
        // yt-dlp (YouTube source #87): status + install from settings (#200)
        .route("/api/ytdlp/status", get(ytdlp::get_status))
        .route("/api/ytdlp/install", post(ytdlp::post_install))
        .route("/api/system/logs", get(get_logs))
        .route("/api/system/storage", get(get_storage))
        .route("/api/system/reset", post(post_reset))
        .route("/api/system/reboot", post(post_reboot))
        .route("/api/system/shutdown", post(post_shutdown))
        // settings (Settings menu, Volumio Nova style)
        .route("/api/settings", get(get_settings).put(put_settings))
        .route(
            "/api/stream-cache",
            get(get_stream_cache).delete(delete_stream_cache),
        )
        .route("/api/settings/modules", put(put_modules))
        // config backup / restore (#40)
        .route("/api/settings/backup", get(get_backup))
        .route("/api/settings/restore", post(post_restore))
        .route("/api/settings/backup/webdav", post(post_backup_webdav))
        .route("/api/settings/restore/webdav", post(post_restore_webdav))
        .route("/api/lastfm/test", post(post_lastfm_test))
        .route("/api/lastfm/token", post(post_lastfm_token))
        .route("/api/lastfm/session", post(post_lastfm_session))
        .route("/api/listenbrainz/test", post(post_listenbrainz_test))
        .route("/api/discord/test", post(post_discord_test))
        .route("/api/listens/stats", get(get_listen_stats))
        .route("/api/alarms", get(get_alarms))
        .route("/api/shares", get(get_shares).post(post_share))
        .route("/api/shares/{token}", delete(delete_share))
        // multiroom / grouping — #23
        // network interfaces (#44)
        .route(
            "/api/network/interfaces",
            get(network::get_interfaces).post(network::post_interface),
        )
        // community plugins (#8)
        .route("/api/plugins", get(plugins::get_plugins))
        .route("/api/plugins/install", post(plugins::post_install))
        .route("/api/plugins/catalog", get(plugins::get_catalog))
        .route(
            "/api/plugins/{id}/install-from-catalog",
            post(plugins::post_install_from_catalog),
        )
        .route("/api/plugins/{id}/enable", post(plugins::post_enable))
        .route("/api/plugins/{id}/disable", post(plugins::post_disable))
        .route("/api/plugins/{id}", delete(plugins::delete_plugin))
        .route("/api/plugins/{id}/call", post(plugins::post_call))
        .route("/api/plugins/{id}/test", post(plugins::post_test))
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
        .route("/api/multiroom/receive", post(multiroom::post_receive))
        // websocket
        .route("/ws", get(ws_handler))
        .route("/ws/audio", get(ws_audio_handler))
        .route("/api/player/output", post(post_output));

    // Public routes even when an access token is configured (#97):
    // authentication, share links (token in the URL) and the DLNA speaker
    // (UPnP has no standard auth mechanism).
    let public = auth::router()
        .route("/api/public/shares/{token}", get(public_share))
        .route("/share/{token}", get(share_page))
        .route("/share/{token}/stream", get(share_stream))
        .route("/share/{token}/stream/{track_id}", get(share_stream_track))
        .route("/dlna/desc.xml", get(dlna_renderer::get_desc))
        .route("/dlna/scpd/{name}", get(dlna_renderer::get_scpd))
        .route("/dlna/avtransport", post(dlna_renderer::post_avtransport))
        .route("/dlna/rendering", post(dlna_renderer::post_rendering))
        // live PCM stream fetched by the Cast receiver (#28) — public like DLNA
        .route("/cast/stream", get(cast::get_stream));

    // The rest of the API is protected by the access token if configured (#97).
    let protected = Router::new()
        .merge(api)
        // Volumio-style v1 REST compatibility (third-party clients) — #76
        .merge(volumio_v1::router())
        // Roon-style "Signal Path" chain — #77
        .merge(signal_path::router())
        // CamillaDSP bridge (status + profile) — #82
        .merge(camilla::router())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));

    Router::new()
        .merge(public)
        .merge(protected)
        // Subsonic has its own auth (u/t/salt, Navidrome style)
        .merge(subsonic::router())
        .route("/", get(index_html))
        .route("/{*path}", get(static_asset))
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
                    Ok(ev) if ev.kind == "state" => {
                        let cur = ev
                            .payload
                            .get("current")
                            .and_then(|c| c.get("id"))
                            .and_then(|i| i.as_str())
                            .map(|s| s.to_string());
                        if cur != last {
                            if let Some(id) = &cur
                                && let Err(e) = library.record_play(id)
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
                let r = state.settings.read().unwrap();
                (r.playback.sleep_timer, r.playback.wake_time.clone())
            };
            let events = {
                let mut a = state.alarms.lock().unwrap();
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
                                state.engine.play_queue(st.queue.clone(), idx);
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
    *state_mr.bound_addr.write().unwrap() = Some(bound);
    // multicast beacon for multiroom peer discovery (#23) — after the
    // bind, to announce the right base URL
    multiroom::spawn_beacon(state_mr);
    tracing::info!("interface web: http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}

// ---------- handlers ----------

async fn get_state(State(s): State<AppState>) -> Json<auris_core::PlayerState> {
    Json(s.engine.state())
}

async fn post_play(
    State(s): State<AppState>,
    Json(body): Json<PlayBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    if let Some(queue) = body.queue {
        let idx = body.index.unwrap_or(0);
        // Adopts the real library Tracks when the uri is scanned:
        // the id of the current track must stay the library one,
        // otherwise "Share" returns "track not found".
        let queue = queue
            .into_iter()
            .map(|t| s.library.get_by_uri(&t.uri).unwrap_or(t))
            .collect::<Vec<_>>();
        // Records played tracks into the library: id lookups
        // (lyrics / infos / share / cover) must land on the
        // track, even if it comes from Browse and was not scanned.
        // http(s) URIs (web radios) are NOT recorded: they are
        // not scanned files.
        for t in &queue {
            if !auris_sources::is_http_uri(&t.uri) {
                let _ = s.library.upsert_track(t);
            }
        }
        s.engine.play_queue(queue, idx);
    } else if let Some(track_id) = body.track_id {
        let t = s
            .library
            .track(&track_id)
            .ok_or_else(|| AurisError::TrackNotFound(track_id.clone()))?;
        s.engine.play_queue(vec![t], 0);
    } else if let Some(uri) = body.uri {
        // a folder is played as "play all": queue filled with its audio files
        let sources = s.sources.clone();
        let uri_stat = uri.clone();
        let handle = tokio::runtime::Handle::current();
        let is_dir = offload_io(move || handle.block_on(sources.stat(&uri_stat)).map(|e| e.is_dir))
            .await
            .unwrap_or(false);
        if is_dir {
            let tracks = browse_tracks_offload(&s.sources, &uri).await?;
            if tracks.is_empty() {
                return Err(AurisError::other("dossier sans fichier audio".to_string()).into());
            }
            let tracks = tracks
                .into_iter()
                .map(|t| s.library.get_by_uri(&t.uri).unwrap_or(t))
                .collect::<Vec<_>>();
            for t in &tracks {
                if !auris_sources::is_http_uri(&t.uri) {
                    let _ = s.library.upsert_track(t);
                }
            }
            s.engine.play_queue(tracks, 0);
            return Ok(Json(s.engine.state()));
        }
        // file: library track if scanned, otherwise playback by uri
        if let Some(t) = s.library.get_by_uri(&uri) {
            s.engine.play_queue(vec![t], 0);
        } else if auris_sources::is_http_uri(&uri) {
            // direct http(s) URL (web radio / remote file): playback by
            // uri without library upsert (not a scanned file)
            let mut t = Track::new(uri.clone(), "http".into());
            t.title = display_title(&uri, &body.title);
            t.finalize_keys();
            s.engine.play_queue(vec![t], 0);
        } else {
            // unscanned track: we create and record it so that
            // id lookups (lyrics / infos / share) work afterwards
            let source_id = auris_sources::parse_src_uri(&uri)
                .map(|(id, _)| id)
                .unwrap_or_default();
            let mut t = Track::new(uri.clone(), source_id);
            t.title = display_title(&uri, &body.title);
            t.finalize_keys();
            let _ = s.library.upsert_track(&t);
            s.engine.play_queue(vec![t], 0);
        }
    } else {
        return Err(AurisError::InvalidUri("uri, track_id ou queue requis".into()).into());
    }
    Ok(Json(s.engine.state()))
}

/// Builds a playable track from a browse entry.
fn track_from_entry(e: BrowseEntry) -> Track {
    let source_id = auris_sources::parse_src_uri(&e.uri)
        .map(|(id, _)| id)
        .unwrap_or_default();
    let mut t = Track::new(e.uri.clone(), source_id);
    t.title = e.name.clone();
    t.size_bytes = e.size;
    t.finalize_keys();
    t
}

/// Builds playable tracks from the audio files of a folder.
/// Recursive browsing (blocking disk/network IO, sometimes slow
/// on a NAS) runs outside async workers to keep the UI responsive.
async fn browse_tracks_offload(
    sources: &Arc<SourcesManager>,
    dir_uri: &str,
) -> ApiResult<Vec<Track>> {
    let sources = sources.clone();
    let uri = dir_uri.to_string();
    let handle = tokio::runtime::Handle::current();
    let entries = offload_io(move || handle.block_on(sources.walk_audio(&uri))).await?;
    Ok(entries.into_iter().map(track_from_entry).collect())
}

async fn post_seek(
    State(s): State<AppState>,
    Json(b): Json<SeekBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.seek(b.secs);
    Json(s.engine.state())
}
async fn post_volume(
    State(s): State<AppState>,
    Json(b): Json<VolumeBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.set_volume(b.volume);
    Json(s.engine.state())
}
async fn post_mute(
    State(s): State<AppState>,
    Json(b): Json<MuteBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.set_muted(b.muted);
    Json(s.engine.state())
}
async fn post_repeat(
    State(s): State<AppState>,
    Json(b): Json<RepeatBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.set_repeat(b.mode);
    Json(s.engine.state())
}
async fn post_shuffle(
    State(s): State<AppState>,
    Json(b): Json<ShuffleBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.set_shuffle(b.enabled);
    Json(s.engine.state())
}

async fn get_queue(State(s): State<AppState>) -> Json<Vec<Track>> {
    Json(s.engine.state().queue)
}
async fn post_queue(
    State(s): State<AppState>,
    Json(t): Json<Track>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    s.engine.enqueue(t);
    Ok(Json(s.engine.state()))
}

/// Adds a URI (file, folder or URL) to the queue.
async fn post_queue_add(
    State(s): State<AppState>,
    Json(b): Json<QueueAddBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    // an http(s) URL is never a folder: skip the network stat
    let is_dir = if auris_sources::is_http_uri(&b.uri) {
        false
    } else {
        let sources = s.sources.clone();
        let uri_stat = b.uri.clone();
        let handle = tokio::runtime::Handle::current();
        offload_io(move || handle.block_on(sources.stat(&uri_stat)).map(|e| e.is_dir))
            .await
            .unwrap_or(false)
    };
    if is_dir {
        for t in browse_tracks_offload(&s.sources, &b.uri).await? {
            s.engine.enqueue(t);
        }
        return Ok(Json(s.engine.state()));
    }
    let source_id = auris_sources::parse_src_uri(&b.uri)
        .map(|(id, _)| id)
        .unwrap_or_default();
    let mut t = Track::new(b.uri.clone(), source_id);
    t.title = display_title(&b.uri, &b.title);
    t.finalize_keys();
    s.engine.enqueue(t);
    Ok(Json(s.engine.state()))
}

/// "Play next": inserts a URI (file, folder or URL) right after the
/// current track in the queue.
async fn post_queue_add_next(
    State(s): State<AppState>,
    Json(b): Json<QueueAddBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    // an http(s) URL is never a folder: skip the network stat
    let is_dir = if auris_sources::is_http_uri(&b.uri) {
        false
    } else {
        let sources = s.sources.clone();
        let uri_stat = b.uri.clone();
        let handle = tokio::runtime::Handle::current();
        offload_io(move || handle.block_on(sources.stat(&uri_stat)).map(|e| e.is_dir))
            .await
            .unwrap_or(false)
    };
    if is_dir {
        let tracks = browse_tracks_offload(&s.sources, &b.uri).await?;
        for t in &tracks {
            if !auris_sources::is_http_uri(&t.uri) {
                let _ = s.library.upsert_track(t);
            }
        }
        s.engine.enqueue_next(tracks);
        return Ok(Json(s.engine.state()));
    }
    let source_id = auris_sources::parse_src_uri(&b.uri)
        .map(|(id, _)| id)
        .unwrap_or_default();
    let mut t = Track::new(b.uri.clone(), source_id);
    t.title = display_title(&b.uri, &b.title);
    t.finalize_keys();
    if !auris_sources::is_http_uri(&t.uri) {
        let _ = s.library.upsert_track(&t);
    }
    s.engine.enqueue_next(vec![t]);
    Ok(Json(s.engine.state()))
}

#[derive(Deserialize)]
struct QueueAppendBody {
    uris: Vec<String>,
    /// Display titles aligned with `uris` (#145); absent = fallback to the URI.
    #[serde(default)]
    titles: Vec<Option<String>>,
}

/// Adds several URIs at the end of the queue in one call (#106 auto "play next":
/// the auto mix feeds the queue without N requests). Each URI is resolved like
/// `POST /api/queue/add` (folder -> recursive, file -> track, upsert
/// library if out of scan).
async fn post_queue_append(
    State(s): State<AppState>,
    Json(b): Json<QueueAppendBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let mut added = 0usize;
    for (i, uri) in b.uris.iter().enumerate() {
        if uri.trim().is_empty() {
            continue;
        }
        let title = b.titles.get(i).cloned().flatten();
        for t in resolve_uri_tracks(&s, uri, &title).await? {
            s.engine.enqueue(t);
            added += 1;
        }
    }
    Ok(Json(serde_json::json!({
        "added": added,
        "state": s.engine.state(),
    })))
}

async fn delete_queue_item(
    State(s): State<AppState>,
    Path(i): Path<usize>,
) -> Json<auris_core::PlayerState> {
    s.engine.remove_queue_item(i);
    Json(s.engine.state())
}

async fn post_queue_move(
    State(s): State<AppState>,
    Json(b): Json<QueueMoveBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    let len = s.engine.state().queue.len();
    if b.from >= len || b.to >= len {
        return Err(ApiError(auris_core::AurisError::other(format!(
            "queue move: index hors limites (file de {len} titres)"
        ))));
    }
    s.engine.move_queue_item(b.from, b.to);
    Ok(Json(s.engine.state()))
}

async fn get_tracks(
    State(s): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<Vec<Track>> {
    let genre = q.get("genre").map(|s| s.as_str());
    let decade = q.get("decade").and_then(|d| d.parse::<u32>().ok());
    // Lightweight list: embedded lyrics stay on the individual route (#73).
    let mut tracks = s.library.tracks_filtered(genre, decade);
    for t in &mut tracks {
        t.lyrics = None;
    }
    Json(tracks)
}

/// `GET /api/library/tracks/page?limit&offset&q&genre&decade` — track page with total
/// (`{total, items}`), for a smooth Tracks tab even with tens of thousands of
/// tracks (#89). Embedded lyrics are removed from the list.
async fn get_tracks_page(
    State(s): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let limit = q
        .get("limit")
        .and_then(|l| l.parse::<usize>().ok())
        .unwrap_or(200)
        .clamp(1, 1000);
    let offset = q
        .get("offset")
        .and_then(|o| o.parse::<usize>().ok())
        .unwrap_or(0);
    let genre = q.get("genre").map(|s| s.as_str());
    let decade = q.get("decade").and_then(|d| d.parse::<u32>().ok());
    let query = q.get("q").map(|s| s.as_str());
    let (total, mut items) = s.library.tracks_page(genre, decade, query, limit, offset);
    for t in &mut items {
        t.lyrics = None;
    }
    Json(serde_json::json!({ "total": total, "items": items }))
}

/// `GET /api/library/tracks/{id}` — full track, extended credits and embedded lyrics included (#73).
async fn get_track(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Track>> {
    let t = s
        .library
        .track(&id)
        .ok_or_else(|| AurisError::TrackNotFound(id.clone()))?;
    Ok(Json(t))
}

/// `GET /api/library/facets` — genre/decade facets for the Nova-style home.
async fn get_facets(State(s): State<AppState>) -> Json<serde_json::Value> {
    let genres: Vec<serde_json::Value> = s
        .library
        .genres()
        .into_iter()
        .map(|g| {
            serde_json::json!({
                "name": g.name,
                "track_count": g.track_count,
                "album_count": g.album_count,
                "cover_url": cover_url(&s, g.cover_track_id.as_ref()),
            })
        })
        .collect();
    let decades: Vec<serde_json::Value> = s
        .library
        .decades()
        .into_iter()
        .map(|d| {
            serde_json::json!({
                "decade": d.decade,
                "track_count": d.track_count,
                "album_count": d.album_count,
                "cover_url": cover_url(&s, d.cover_track_id.as_ref()),
            })
        })
        .collect();
    Json(serde_json::json!({ "genres": genres, "decades": decades }))
}

/// `GET /api/library/stats` — global index counters (Volumio `collectionstats` equivalent, #74).
async fn get_library_stats(State(s): State<AppState>) -> Json<LibraryStats> {
    Json(s.library.stats())
}

/// `GET /api/library/loudness/{id}` — integrated loudness (LUFS) in cache for a
/// track (null if not measured) — #37.
async fn get_loudness(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "track_id": id,
        "lufs": s.library.loudness_get(&id),
        "cached_count": s.library.loudness_count(),
    }))
}

/// `POST /api/library/loudness/scan` — starts the R128 analysis of the whole
/// library in the background (full decode of local files) and
/// caches the LUFS of each track. Returns the counters immediately.
async fn post_loudness_scan(State(s): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let lib = s.library.clone();
    let sources = s.sources.clone();
    std::thread::spawn(move || {
        let tracks = lib.tracks();
        let mut ok = 0usize;
        let mut failed = 0usize;
        for t in &tracks {
            let Some(path) = sources.local_path_for_uri(&t.uri) else {
                failed += 1;
                continue;
            };
            match auris_player::loudness::analyze_file(&path) {
                Ok(lufs) if lufs.is_finite() => {
                    if lib.loudness_set(&t.id, lufs).is_ok() {
                        ok += 1;
                    } else {
                        failed += 1;
                    }
                }
                _ => failed += 1,
            }
        }
        tracing::info!("loudness scan terminé: {ok} pistes analysées, {failed} sans mesure");
    });
    Ok(Json(serde_json::json!({
        "started": true,
        "total": s.library.track_count(),
        "cached": s.library.loudness_count(),
    })))
}

/// `GET /api/library/history?limit=50` — recently played tracks (most recent first),
/// each with `last_played` (Unix timestamp) — #69.
async fn get_history(
    State(s): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<Vec<serde_json::Value>> {
    let limit = q
        .get("limit")
        .and_then(|l| l.parse::<usize>().ok())
        .unwrap_or(50)
        .clamp(1, 500);
    let out = s
        .library
        .history_tracks(limit)
        .into_iter()
        .map(|(t, played_at)| {
            let mut v = serde_json::to_value(&t).unwrap_or_default();
            if let Some(m) = v.as_object_mut() {
                m.insert("last_played".into(), played_at.into());
            }
            v
        })
        .collect();
    Json(out)
}

/// `GET /api/favorites` — favorite IDs (tracks / albums / artists).
async fn get_favorites(State(s): State<AppState>) -> Json<Favorites> {
    Json(s.library.favorites())
}

#[derive(Deserialize)]
struct FavToggleBody {
    kind: FavKind,
    id: String,
}

/// `POST /api/favorites/toggle` — toggles a favorite, returns the new state.
async fn post_favorite_toggle(
    State(s): State<AppState>,
    Json(b): Json<FavToggleBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let favorited = s.library.toggle_favorite(b.kind, &b.id)?;
    Ok(Json(serde_json::json!({
        "kind": b.kind,
        "id": b.id,
        "favorited": favorited,
    })))
}

/// `GET /api/favorites/resolved` — favorites resolved to full objects (for the Favorites view).
async fn get_favorites_resolved(State(s): State<AppState>) -> Json<serde_json::Value> {
    let tracks = s.library.favorite_tracks();
    let albums: Vec<serde_json::Value> = s
        .library
        .favorite_albums()
        .into_iter()
        .map(|a| {
            let mut v = serde_json::to_value(&a).unwrap_or_default();
            if let Some(u) = cover_url(&s, a.cover_track_id.as_ref()) {
                v["cover_url"] = serde_json::Value::String(u);
            }
            v
        })
        .collect();
    let artists = s.library.favorite_artists();
    Json(serde_json::json!({
        "tracks": tracks,
        "albums": albums,
        "artists": artists,
    }))
}

/// `GET /api/pins` — pinned IDs (albums / playlists / radios), #70.
async fn get_pins(State(s): State<AppState>) -> Json<Pins> {
    Json(s.library.pins())
}

#[derive(Deserialize)]
struct PinToggleBody {
    kind: PinKind,
    id: String,
}

/// `POST /api/pins/toggle` — toggles a pin, returns the new state.
async fn post_pin_toggle(
    State(s): State<AppState>,
    Json(body): Json<PinToggleBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if body.id.trim().is_empty() {
        return Err(AurisError::other("id vide".to_string()).into());
    }
    let on = s.library.toggle_pin(body.kind, &body.id)?;
    Ok(Json(serde_json::json!({
        "kind": body.kind,
        "id": body.id,
        "pinned": on,
    })))
}

/// `GET /api/pins/resolved` — resolved pins: albums (with cover_url) and full
/// playlists, radios as raw IDs/URLs (resolved client-side in the radio list).
async fn get_pins_resolved(State(s): State<AppState>) -> Json<serde_json::Value> {
    let albums: Vec<serde_json::Value> = s
        .library
        .pinned_albums()
        .into_iter()
        .map(|a| {
            let mut v = serde_json::to_value(&a).unwrap_or_default();
            if let Some(u) = cover_url(&s, a.cover_track_id.as_ref()) {
                v["cover_url"] = serde_json::Value::String(u);
            }
            v
        })
        .collect();
    let playlists = s.library.pinned_playlists();
    let radios = s.library.pins().radios;
    Json(serde_json::json!({
        "albums": albums,
        "playlists": playlists,
        "radios": radios,
    }))
}
async fn get_albums(State(s): State<AppState>) -> Json<serde_json::Value> {
    let albums = s.library.albums();
    let with_covers: Vec<serde_json::Value> = albums
        .into_iter()
        .map(|a| {
            let mut v = serde_json::to_value(&a).unwrap_or_default();
            if let Some(u) = cover_url(&s, a.cover_track_id.as_ref()) {
                v["cover_url"] = serde_json::Value::String(u);
            }
            v
        })
        .collect();
    Json(serde_json::Value::Array(with_covers))
}
async fn get_album(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let (album, tracks) = s
        .library
        .album(&id)
        .ok_or_else(|| AurisError::AlbumNotFound(id.clone()))?;
    Ok(Json(serde_json::json!({
        "album": album,
        "tracks": tracks,
        "cover_url": cover_url(&s, album.cover_track_id.as_ref()),
    })))
}
async fn get_artists(State(s): State<AppState>) -> Json<Vec<auris_core::Artist>> {
    Json(s.library.artists())
}
async fn get_artist(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let (artist, albums) = s
        .library
        .artist(&id)
        .ok_or_else(|| AurisError::ArtistNotFound(id.clone()))?;
    let tracks = s.library.artist_tracks(&id).unwrap_or_default();
    // Enrichments for the artist page: genres, year range, total duration, cached bio.
    let mut genres: Vec<String> = tracks
        .iter()
        .filter_map(|t| t.genre.clone())
        .flat_map(|g| {
            g.split(';')
                .map(|s| s.trim().to_string())
                .collect::<Vec<_>>()
        })
        .filter(|g| !g.is_empty())
        .collect();
    genres.sort();
    genres.dedup();
    let years: Vec<u32> = tracks.iter().filter_map(|t| t.year).collect();
    let duration_secs: f64 = tracks.iter().filter_map(|t| t.duration_secs).sum();
    let bio = s.library.bio_get(&artist.name.to_lowercase());
    Ok(Json(serde_json::json!({
        "artist": artist,
        "albums": albums,
        "tracks": tracks,
        "genres": genres,
        "year_min": years.iter().min().copied(),
        "year_max": years.iter().max().copied(),
        "duration_secs": duration_secs,
        "bio": bio,
        "cover_url": cover_url(&s, albums.iter().find_map(|a| a.cover_track_id.as_ref())),
    })))
}
/// Filters the "external sources" group by source (#186): keeps only
/// entries whose URI is `src://<source_id>/...` (non-`src://` URIs — e.g.
/// `upnp://` — are excluded when a filter is requested).
fn sources_group_filtered(
    items: Vec<auris_core::BrowseEntry>,
    source: Option<&str>,
) -> Vec<auris_core::BrowseEntry> {
    match source.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sid) => items
            .into_iter()
            .filter(|e| {
                auris_sources::parse_src_uri(&e.uri)
                    .map(|(id, _)| id == sid)
                    .unwrap_or(false)
            })
            .collect(),
        None => items,
    }
}

async fn get_search(
    State(s): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<SearchResults> {
    let query = q.get("q").cloned().unwrap_or_default();
    let source = q.get("source").map(String::as_str);
    let mut res = s.library.search_grouped(&query, source);
    // Radio group (#38): favorites + built-in + radio sources, scored like the rest.
    let terms = search_semantic::query_terms(&query);
    let rl = radios::list_radios(&s);
    let mut scored: Vec<(f64, RadioEntry)> = rl
        .favorites
        .into_iter()
        .chain(rl.builtin)
        .chain(rl.sources)
        .map(|r| {
            let sc = search_semantic::score_fields(&terms, &[(&r.name, 3.0)]);
            (sc, r)
        })
        .filter(|(sc, _)| *sc > 0.0 || terms.is_empty()) // q empty = all
        .collect();
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
    });
    let total = scored.len();
    res.radios = SearchGroup {
        total,
        items: scored
            .into_iter()
            .take(auris_library::SEARCH_CAP)
            .map(|(_, r)| r)
            .collect(),
    };
    // External sources group (Qobuz #25): search delegated to the backends
    // that support it (the others return an empty list). #186: filtered
    // by source if `source=` is present.
    let src_items = sources_group_filtered(s.sources.search_sources(&query).await, source);
    let total = src_items.len();
    res.sources = SearchGroup {
        total,
        items: src_items
            .into_iter()
            .take(auris_library::SEARCH_CAP)
            .collect(),
    };
    Json(res)
}
/// `cover_url` for a `cover_track_id`, only when the cover is actually stored
/// (#372): clients probe `/api/library/cover/{id}` as soon as the URL is set,
/// so an unguarded URL means one 404 per cover in the browser console.
fn cover_url(s: &AppState, cover_track_id: Option<&String>) -> Option<String> {
    let id = cover_track_id?;
    s.library
        .has_cover_stored(id)
        .then(|| format!("/api/library/cover/{id}"))
}

async fn get_cover(State(s): State<AppState>, Path(track_id): Path<String>) -> Response {
    match s.library.cover(&track_id) {
        Some(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "image/jpeg")],
            bytes,
        )
            .into_response(),
        // No stored art: 204 instead of 404, no console noise for probing clients (#372).
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

/// Blocking HTTP GET (6 s max) via the injected fetcher, or reqwest by default.
/// Returns the body if the response is 2xx, otherwise None.
fn http_get(s: &AppState, url: &str) -> Option<String> {
    if let Some(f) = &s.ext_http {
        return f(url);
    }
    let url = url.to_string();
    std::thread::spawn(move || {
        reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(6))
            .build()
            .ok()?
            .get(&url)
            .send()
            .ok()?
            .error_for_status()
            .ok()?
            .text()
            .ok()
    })
    .join()
    .ok()?
}

/// Async version of `http_get` (does not block the tokio executor).
async fn http_get_async(s: &AppState, url: &str) -> Option<String> {
    let s = s.clone();
    let url = url.to_string();
    tokio::task::spawn_blocking(move || http_get(&s, &url))
        .await
        .ok()
        .flatten()
}

/// Probes a track's embedded metadata (blocking probe, delegated).
async fn probe_track_meta(s: &AppState, t: &Track) -> ApiResult<TrackMeta> {
    let reader = s.sources.open_uri(&t.uri).await?;
    let ext = t
        .uri
        .rsplit('.')
        .next()
        .unwrap_or("")
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_string();
    // Local path if available: ffprobe reads the file directly (#54).
    let local_path = s.sources.local_path_for_uri(&t.uri);
    tokio::task::spawn_blocking(move || {
        probe_meta_with_path(reader, &ext, local_path).map(|(m, _, _)| m)
    })
    .await
    .map_err(|e| AurisError::other(format!("join sonde: {e}")))?
    .map_err(ApiError)
}

/// GET /api/lyrics/{track_id} — lyrics of a track.
/// Source 1: embedded tag (USLT/LYRICS, often in LRC format).
/// Source 2: lrclib.net (exact match then search).
/// Response: { track_id, source: "tag"|"lrclib"|"none", plain, synced: [[secs, line], ...] }.
async fn get_lyrics(
    State(s): State<AppState>,
    Path(track_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let t = s
        .library
        .track(&track_id)
        .ok_or_else(|| AurisError::TrackNotFound(track_id.clone()))?;
    let meta = probe_track_meta(&s, &t).await?;
    if let Some(raw) = meta.lyrics.filter(|l| !l.trim().is_empty()) {
        return Ok(Json(serde_json::json!({
            "track_id": track_id,
            "source": "tag",
            "plain": lyrics::plain_text(&raw),
            "synced": lyrics::parse_lrc(&raw),
        })));
    }
    let title = meta
        .title
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| t.title.clone());
    let artist = meta
        .artist
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| t.artist.clone());
    let album = meta
        .album
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| t.album.clone());
    let duration = meta
        .duration_secs
        .or(t.duration_secs)
        .map(|d| d.round() as u64)
        .unwrap_or(0);
    // 1) lrclib exact match
    let url = format!(
        "https://lrclib.net/api/get?artist_name={}&track_name={}&album_name={}&duration={}",
        urlencode(&artist),
        urlencode(&title),
        urlencode(&album),
        duration
    );
    let pick = |v: &serde_json::Value| -> Option<(Option<String>, Option<String>)> {
        let synced = v.get("syncedLyrics").and_then(|x| x.as_str());
        let plain = v.get("plainLyrics").and_then(|x| x.as_str());
        if synced.map(|x| !x.is_empty()).unwrap_or(false)
            || plain.map(|x| !x.is_empty()).unwrap_or(false)
        {
            Some((
                synced.filter(|x| !x.is_empty()).map(str::to_string),
                plain.filter(|x| !x.is_empty()).map(str::to_string),
            ))
        } else {
            None
        }
    };
    let mut hit = http_get_async(&s, &url)
        .await
        .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
        .and_then(|v| pick(&v));
    // 2) lrclib search
    if hit.is_none() {
        let url = format!(
            "https://lrclib.net/api/search?track_name={}&artist_name={}",
            urlencode(&title),
            urlencode(&artist)
        );
        hit = http_get_async(&s, &url)
            .await
            .and_then(|body| serde_json::from_str::<Vec<serde_json::Value>>(&body).ok())
            .and_then(|arr| arr.iter().find_map(pick));
    }
    let Some((synced_raw, plain_raw)) = hit else {
        return Ok(Json(serde_json::json!({
            "track_id": track_id,
            "source": "none",
            "plain": serde_json::Value::Null,
            "synced": Vec::<serde_json::Value>::new(),
        })));
    };
    let plain = plain_raw
        .filter(|p| !p.trim().is_empty())
        .or_else(|| synced_raw.as_deref().map(lyrics::plain_text))
        .unwrap_or_default();
    let synced = synced_raw
        .as_deref()
        .map(lyrics::parse_lrc)
        .unwrap_or_default();
    Ok(Json(serde_json::json!({
        "track_id": track_id,
        "source": "lrclib",
        "plain": plain,
        "synced": synced,
    })))
}

/// GET /api/infos/{track_id} — current playback info: track metadata,
/// album, embedded comment and Wikipedia bio of the artist (sled cache).
async fn get_infos(
    State(s): State<AppState>,
    Path(track_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let t = s
        .library
        .track(&track_id)
        .ok_or_else(|| AurisError::TrackNotFound(track_id.clone()))?;
    let meta = probe_track_meta(&s, &t).await?;
    let album =
        s.library.albums().into_iter().find(|a| {
            format!("{}|{}", a.artist.to_lowercase(), a.title.to_lowercase()) == t.album_key
        });
    let artist_name = meta
        .album_artist
        .clone()
        .filter(|v| !v.is_empty())
        .or_else(|| meta.artist.clone().filter(|v| !v.is_empty()))
        .filter(|v| v != "Artiste inconnu")
        .unwrap_or_else(|| t.album_artist.clone());
    // Wikipedia bio: sled cache first, otherwise fr then en
    let (bio, bio_source) = match s.library.bio_get(&t.artist_key) {
        Some(b) => (Some(b), "cache"),
        None => {
            let enc = urlencode(&artist_name);
            let mut found = None;
            for lang in ["fr", "en"] {
                let url = format!("https://{lang}.wikipedia.org/api/rest_v1/page/summary/{enc}");
                if let Some(extract) = http_get_async(&s, &url)
                    .await
                    .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
                    .and_then(|v| {
                        v.get("extract")
                            .and_then(|x| x.as_str())
                            .map(str::to_string)
                    })
                    .filter(|x| !x.trim().is_empty())
                {
                    let _ = s.library.bio_set(&t.artist_key, &extract);
                    found = Some(extract);
                    break;
                }
            }
            match found {
                Some(b) => (Some(b), "wikipedia"),
                None => (None, "none"),
            }
        }
    };
    Ok(Json(serde_json::json!({
        "track_id": track_id,
        "title": t.title,
        "artist": t.artist,
        "album": t.album,
        "album_artist": artist_name,
        "track_number": t.track_number,
        "disc_number": t.disc_number,
        "year": t.year,
        "genre": t.genre,
        "duration_secs": t.duration_secs,
        "format": t.format,
        // BPM estimated at playback time (embedded analysis, automix #121) if known
        "bpm": s.engine.bpm_of(&t.uri),
        "comment": meta.comment,
        // extended credits (#73), read at scan time and stored on the track
        "composer": t.composer,
        "producer": t.producer,
        "label": t.label,
        "publisher": t.publisher,
        "isrc": t.isrc,
        "copyright": t.copyright,
        "lyrics_embedded": t.lyrics.is_some(),
        "album_info": album.as_ref().map(|a| serde_json::json!({
            "id": a.id,
            "title": a.title,
            "artist": a.artist,
            "year": a.year,
            "track_count": a.track_count,
            "duration_secs": a.duration_secs,
            "label": a.label,
            "publisher": a.publisher,
            "copyright": a.copyright,
            "cover_url": cover_url(&s, a.cover_track_id.as_ref()),
        })),
        "bio": bio,
        "bio_source": bio_source,
        // MusicBrainz entry (#26): tagged MBID or artist+title search (10 min cache)
        "musicbrainz": if lastfm::mb_enabled(&s) {
            lastfm::mb_cache(&s).ficha(&t).await
        } else {
            serde_json::Value::Null
        },
    })))
}
/// #463 — only file-based sources can be (re)scanned; streaming kinds and
/// the live input have no local files to index. Rejected as a 400.
fn ensure_scannable_source(s: &Source) -> ApiResult<()> {
    if s.kind.is_scannable() {
        Ok(())
    } else {
        Err(ApiError(AurisError::other(format!(
            "la source « {} » n'est pas scannable (pas une source de fichiers)",
            s.name
        ))))
    }
}

async fn post_scan(
    State(s): State<AppState>,
    Json(b): Json<ScanBody>,
) -> ApiResult<Json<serde_json::Value>> {
    match b.source_id {
        Some(id) => {
            let src = s
                .sources
                .get(&id)
                .ok_or_else(|| ApiError(AurisError::SourceNotFound(id.clone())))?;
            ensure_scannable_source(&src)?;
            s.library.scan_source(&id)?;
        }
        None => s.library.scan_all()?,
    }
    Ok(Json(
        serde_json::to_value(s.library.scan_status()).unwrap_or_default(),
    ))
}
async fn get_scan_status(State(s): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::to_value(s.library.scan_status()).unwrap_or_default())
}

async fn get_sources(State(s): State<AppState>) -> Json<Vec<Source>> {
    Json(s.sources.list())
}
async fn post_source(
    State(s): State<AppState>,
    Json(src): Json<Source>,
) -> ApiResult<Json<Source>> {
    s.sources.add(src.clone())?;
    s.persist_sources();
    Ok(Json(src))
}
async fn delete_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    s.sources.remove(&id)?;
    s.health.forget(&id);
    s.persist_sources();
    Ok(Json(serde_json::json!({ "removed": id })))
}

/// `GET /api/sources/health` — latest known health probes (#117).
async fn get_source_health(State(s): State<AppState>) -> Json<Vec<SourceHealth>> {
    Json(s.health.list())
}

/// `POST /api/sources/{id}/probe` — immediate probe of a source (#117):
/// root listing + read of a snippet, result persisted.
async fn probe_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<SourceHealth>> {
    let sources = s.sources.clone();
    let handle = tokio::runtime::Handle::current();
    let h = offload_io(move || Ok(handle.block_on(sources.probe(&id)))).await?;
    s.health.record(h.clone());
    Ok(Json(h))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TestPlaybackBody {
    /// Explicit track id (`src://<id>/track/<id>` tail). When absent, the
    /// first audio entry of the source favorites is probed (#538).
    #[serde(default)]
    track_id: Option<String>,
}

/// `POST /api/sources/{id}/test-playback` — resolves one track's signed
/// stream URL server-side to verify the source credentials (#538, Qobuz
/// « Tester la lecture »). The signed URL itself is never returned.
async fn test_playback(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<TestPlaybackBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let backend = s
        .sources
        .backend(&id)
        .ok_or_else(|| ApiError(AurisError::SourceNotFound(id.clone())))?;
    let (track_id, track_name) = match b.track_id {
        Some(t) if !t.trim().is_empty() => (t.trim().to_string(), None),
        _ => {
            let sources = s.sources.clone();
            let handle = tokio::runtime::Handle::current();
            let uri = format!("src://{id}/favorites/tracks");
            let entries = offload_io(move || handle.block_on(sources.browse(&uri))).await?;
            let entry = entries.iter().find(|e| e.is_audio).ok_or_else(|| {
                ApiError(AurisError::other(
                    "aucune piste audio dans les favoris pour le test de lecture".to_string(),
                ))
            })?;
            let tid = entry
                .uri
                .rsplit('/')
                .next()
                .filter(|x| !x.is_empty())
                .ok_or_else(|| ApiError(AurisError::other("uri de piste invalide".to_string())))?
                .to_string();
            (tid, Some(entry.name.clone()))
        }
    };
    let (url, format) = backend.test_track(&track_id).await.map_err(ApiError)?;
    if url.trim().is_empty() {
        return Err(ApiError(AurisError::other(
            "la source a renvoyé une URL de lecture vide".to_string(),
        )));
    }
    Ok(Json(serde_json::json!({
        "ok": true,
        "track_id": track_id,
        "track": track_name,
        "format": format,
        "url_ok": true,
    })))
}

#[derive(Deserialize)]
struct MoveBody {
    /// -1 = up, +1 = down in the source order (#117). Legacy; prefer `to`.
    #[serde(default)]
    dir: Option<i32>,
    /// Target index of the source order — drag & drop (#464). Wins over `dir`.
    #[serde(default)]
    to: Option<usize>,
}

/// `POST /api/sources/{id}/move` — reorders sources (try priority, #117).
/// Accepts `to` (absolute index, drag & drop #464) or legacy `dir` (+-1).
async fn move_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<MoveBody>,
) -> ApiResult<Json<serde_json::Value>> {
    match (b.to, b.dir) {
        (Some(to), _) => s.sources.move_source_to(&id, to)?,
        (None, Some(dir)) => s.sources.move_source(&id, dir)?,
        (None, None) => {
            return Err(ApiError(AurisError::other(
                "corps vide : attendu `to` (index) ou `dir` (+-1)".to_string(),
            )));
        }
    }
    s.persist_sources();
    let order: Vec<String> = s.sources.list().iter().map(|x| x.id.clone()).collect();
    Ok(Json(serde_json::json!({ "id": id, "order": order })))
}
async fn put_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(mut src): Json<Source>,
) -> ApiResult<Json<Source>> {
    if src.id != id {
        return Err(
            AurisError::other("l'id du corps doit correspondre a l'URL".to_string()).into(),
        );
    }
    src.id = id.clone();
    s.sources.update(src.clone())?;
    // the address/params changed: the previous health probe is stale (#314)
    s.health.forget(&id);
    s.persist_sources();
    // re-probe in the background so the badge reflects the new address
    let sources = s.sources.clone();
    let health = s.health.clone();
    tokio::spawn(async move {
        let h = sources.probe(&id).await;
        health.record(h);
    });
    Ok(Json(src))
}
async fn patch_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<ToggleBody>,
) -> ApiResult<Json<serde_json::Value>> {
    s.sources.set_enabled(&id, b.enabled)?;
    s.persist_sources();
    Ok(Json(serde_json::json!({ "id": id, "enabled": b.enabled })))
}
async fn get_browse(
    State(s): State<AppState>,
    Query(q): Query<BrowseQuery>,
) -> ApiResult<Json<Vec<auris_core::BrowseEntry>>> {
    let sources = s.sources.clone();
    let uri = q.uri.clone();
    // Unless the source opts in (Qobuz magazine articles #510: shown, not
    // playable), browse only shows folders and audio files (the other
    // files stay accessible via ZIP export / copy, which go through
    // walk_all and are not filtered here).
    let keeps_non_audio = match resolve_uri(&uri) {
        Ok(UriRef::Src { source_id, .. }) => sources
            .backend(&source_id)
            .map(|b| b.browse_keeps_non_audio())
            .unwrap_or(false),
        _ => false,
    };
    let handle = tokio::runtime::Handle::current();
    let mut entries = offload_io(move || handle.block_on(sources.browse(&uri))).await?;
    if !keeps_non_audio {
        entries.retain(|e| e.is_dir || e.is_audio);
    }
    Ok(Json(entries))
}

/// Recursive walk: all audio files under a folder (or the file
/// itself if the URI points to an audio file).
async fn get_browse_tree(
    State(s): State<AppState>,
    Query(q): Query<BrowseQuery>,
) -> ApiResult<Json<Vec<BrowseEntry>>> {
    let sources = s.sources.clone();
    let uri = q.uri.clone();
    let handle = tokio::runtime::Handle::current();
    let out = offload_io(move || {
        handle.block_on(async {
            let entry = sources.stat(&uri).await?;
            if entry.is_dir {
                sources.walk_audio(&uri).await
            } else if entry.is_audio {
                Ok(vec![entry])
            } else {
                Ok(Vec::new())
            }
        })
    })
    .await?;
    Ok(Json(out))
}

/// Recognized image extensions for a folder cover.
const COVER_EXTS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
/// Priority cover file names (cover.jpg, folder.jpg...).
const COVER_NAMES: [&str; 6] = ["cover", "folder", "front", "albumart", "art", "thumb"];

/// Folder cover (Browse view): image file in the folder
/// (cover.jpg, folder.jpg...), otherwise embedded cover of the first
/// audio file. `None` if none.
async fn browse_cover(
    sources: &SourcesManager,
    uri: &str,
) -> auris_core::Result<Option<(Vec<u8>, &'static str)>> {
    use std::io::Read as _;
    // Source-provided cover URL (e.g. archive.org item thumbnail #246): one
    // cheap GET, instead of one metadata probe + audio probe per list entry.
    if let Ok(UriRef::Src { source_id, path }) = resolve_uri(uri)
        && let Some(b) = sources.backend(&source_id)
        && let Some(url) = b.cover_url(&path)
    {
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        let resp = client
            .get(&url)
            .send()
            .map_err(|e| auris_core::AurisError::Network(format!("cover GET {url}: {e}")))?;
        if !resp.status().is_success() {
            return Ok(None);
        }
        let ct_hdr = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let buf = resp
            .bytes()
            .map_err(|e| auris_core::AurisError::Network(format!("cover GET {url}: {e}")))?;
        let ct = if ct_hdr.starts_with("image/") {
            // keep only the static mime part
            match ct_hdr.split(';').next().unwrap_or("").trim() {
                "image/png" => "image/png",
                "image/webp" => "image/webp",
                "image/gif" => "image/gif",
                _ => "image/jpeg",
            }
        } else {
            content_type_for_image(&url, &buf)
        };
        return Ok(Some((buf.to_vec(), ct)));
    }
    let entries = sources.browse(uri).await?;
    let files: Vec<&BrowseEntry> = entries.iter().filter(|e| !e.is_dir).collect();
    let ext_of =
        |e: &BrowseEntry| -> String { e.name.rsplit('.').next().unwrap_or("").to_lowercase() };
    let img = COVER_NAMES
        .iter()
        .find_map(|want| {
            files.iter().copied().find(|e| {
                let lower = e.name.to_lowercase();
                let stem = lower.rsplit('.').next().unwrap_or(lower.as_str());
                stem == *want && COVER_EXTS.contains(&ext_of(e).as_str())
            })
        })
        .or_else(|| {
            files
                .iter()
                .copied()
                .find(|e| COVER_EXTS.contains(&ext_of(e).as_str()))
        });
    if let Some(e) = img {
        let r = sources.open_uri(&e.uri).await?;
        let mut buf = Vec::new();
        std::io::Read::take(r, 15 * 1024 * 1024)
            .read_to_end(&mut buf)
            .map_err(|e| AurisError::other(format!("lecture pochette: {e}")))?;
        let ct = content_type_for_image(&e.name, &buf);
        return Ok(Some((buf, ct)));
    }
    let audio = files
        .iter()
        .copied()
        .filter(|e| e.is_audio)
        .min_by_key(|e| e.name.to_lowercase());
    if let Some(e) = audio {
        let ext = ext_of(e);
        let r = sources.open_uri(&e.uri).await?;
        if let Ok((meta, _, _)) = auris_player::probe_meta(r, &ext)
            && let Some(c) = meta.cover
        {
            let ct = content_type_for_image(&e.name, &c);
            return Ok(Some((c, ct)));
        }
    }
    Ok(None)
}

async fn get_browse_cover(State(s): State<AppState>, Query(q): Query<BrowseQuery>) -> Response {
    let sources = s.sources.clone();
    let uri = q.uri.clone();
    let handle = tokio::runtime::Handle::current();
    // browse + open the 1st audio file + metadata probe:
    // all blocking -> outside async workers.
    let res = offload_io(move || handle.block_on(browse_cover(&sources, &uri))).await;
    match res {
        Ok(Some((bytes, ct))) => {
            (StatusCode::OK, [(header::CONTENT_TYPE, ct)], bytes).into_response()
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "pas de pochette pour ce dossier"})),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": e.0.to_string()})),
        )
            .into_response(),
    }
}

#[derive(serde::Deserialize)]
struct UpnpDiscoverQuery {
    force: Option<bool>,
}

async fn get_upnp_discover(
    State(s): State<AppState>,
    Query(q): Query<UpnpDiscoverQuery>,
) -> Json<serde_json::Value> {
    // force=1: new SSDP discovery (UI "refresh" button);
    // otherwise the manager cache (TTL 30 s) is used.
    let devs = if q.force.unwrap_or(false) {
        s.sources.refresh_upnp()
    } else {
        s.sources.discover_upnp()
    };
    Json(serde_json::to_value(devs).unwrap_or_default())
}

/// Removable disks (USB) detected by the OS.
async fn get_usb_devices() -> Json<serde_json::Value> {
    Json(serde_json::to_value(discover_removable()).unwrap_or_default())
}

/// Copy (import) of a file/folder from one source to a folder of
/// another source (e.g. NAS -> USB stick).
async fn post_copy(
    State(s): State<AppState>,
    Json(b): Json<CopyBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let report = s.sources.copy(&b.from, &b.to).await?;
    Ok(Json(serde_json::to_value(report).unwrap_or_default()))
}

/// Builds the ZIP archive (stored) of a source URI: file or folder.
async fn build_zip_from_uri(sources: &SourcesManager, uri: &str) -> ApiResult<Vec<u8>> {
    let entry = sources.stat(uri).await?;
    let mut z = ZipWriter::new();
    if entry.is_dir {
        // prefix to strip for internal names: src://<id>/<dir_rel>/
        let (src_id, dir_rel) = auris_sources::parse_src_uri(uri)
            .ok_or_else(|| AurisError::InvalidUri(uri.to_string()))?;
        let prefix = format!("src://{}/{}/", src_id, dir_rel.trim_matches('/'));
        let files = sources.walk_all(uri).await?;
        for f in files {
            let rel = f.uri.strip_prefix(&prefix).unwrap_or(&f.uri);
            let name = format!("{}/{}", entry.name, rel);
            let reader = sources.open_uri(&f.uri).await?;
            z.add_stream(&name, reader, f.size)
                .map_err(AurisError::Io)?;
        }
    } else {
        let reader = sources.open_uri(uri).await?;
        z.add_stream(&entry.name, reader, entry.size)
            .map_err(AurisError::Io)?;
    }
    Ok(z.finish())
}

fn zip_response(bytes: Vec<u8>, name: &str) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/zip"),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\"").as_str(),
            ),
        ],
        bytes,
    )
        .into_response()
}

/// ZIP export of a file or folder from a source (download).
async fn get_export(
    State(s): State<AppState>,
    Query(q): Query<ExportQuery>,
) -> ApiResult<Response> {
    let bytes = build_zip_from_uri(&s.sources, &q.uri).await?;
    let base = s
        .sources
        .stat(&q.uri)
        .await
        .map(|e| e.name)
        .unwrap_or_else(|_| "export".into());
    let name = q
        .name
        .map(|n| format!("{n}.zip"))
        .unwrap_or_else(|| zip_download_name(&base));
    Ok(zip_response(bytes, &name))
}

// ---------- config backup / restore (#40) ----------

#[derive(Deserialize)]
struct WebdavBody {
    /// WebDAV base URL (backup) or full file URL (restore).
    url: String,
    /// File name for the WebDAV upload (default: `auris-backup-<ts>.zip`).
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    password: Option<String>,
}

/// Builds the backup ZIP: manifest + config.toml + user data
/// (favorites, pins, playlists, history, shares, settings).
/// The library index (sled `tracks`/`albums`...) is NOT included:
/// it is rebuilt by a scan.
fn build_backup_zip(s: &AppState) -> ApiResult<Vec<u8>> {
    let jerr = |e: serde_json::Error| AurisError::other(format!("json: {e}"));
    let mut z = ZipWriter::new();
    let manifest = serde_json::json!({
        "app": "auris",
        "version": env!("CARGO_PKG_VERSION"),
        "created_at": chrono::Utc::now().timestamp(),
        "includes": ["config.toml", "favorites", "pins", "playlists", "history", "shares", "settings"],
    });
    z.add_file("manifest.json", manifest.to_string().as_bytes());
    if let Ok(cfg) = std::fs::read(s.data_dir.join("config.toml")) {
        z.add_file("config.toml", &cfg);
    }
    let lib = &s.library;
    z.add_file(
        "data/favorites.json",
        &serde_json::to_vec(&lib.favorites()).map_err(jerr)?,
    );
    z.add_file(
        "data/pins.json",
        &serde_json::to_vec(&lib.pins()).map_err(jerr)?,
    );
    z.add_file(
        "data/playlists.json",
        &serde_json::to_vec(&lib.playlists()).map_err(jerr)?,
    );
    z.add_file(
        "data/history.json",
        &serde_json::to_vec(&lib.history(500)).map_err(jerr)?,
    );
    z.add_file(
        "data/shares.json",
        &serde_json::to_vec(&lib.shares()).map_err(jerr)?,
    );
    let settings = s.settings.read().unwrap_or_else(|e| e.into_inner()).clone();
    z.add_file(
        "data/settings.json",
        &serde_json::to_vec(&settings).map_err(jerr)?,
    );
    Ok(z.finish())
}

/// Restores a backup ZIP produced by [`build_backup_zip`].
fn restore_from_zip(s: &AppState, bytes: &[u8]) -> ApiResult<Json<serde_json::Value>> {
    let entries = read_zip(bytes).map_err(|e| AurisError::other(format!("zip illisible: {e}")))?;
    let n_files = entries.len();
    let jerr = |e: serde_json::Error| AurisError::other(format!("json: {e}"));
    let mut restored = serde_json::Map::new();
    let mut config_restored = false;
    for (name, data) in &entries {
        match name.as_str() {
            "config.toml" => {
                let dst = s.data_dir.join("config.toml");
                if dst.exists() {
                    let _ = std::fs::copy(&dst, s.data_dir.join("config.toml.bak"));
                }
                std::fs::write(&dst, data)
                    .map_err(|e| AurisError::other(format!("ecriture config.toml: {e}")))?;
                config_restored = true;
            }
            "data/favorites.json" => {
                let f: Favorites = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_favorites(&f)?;
                restored.insert("favorites".into(), true.into());
            }
            "data/pins.json" => {
                let p: Pins = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_pins(&p)?;
                restored.insert("pins".into(), true.into());
            }
            "data/playlists.json" => {
                let ps: Vec<Playlist> = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_playlists(&ps)?;
                restored.insert("playlists".into(), ps.len().into());
            }
            "data/history.json" => {
                let h: Vec<HistoryEntry> = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_history(&h)?;
                restored.insert("history".into(), h.len().into());
            }
            "data/shares.json" => {
                let ss: Vec<ShareLink> = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_shares(&ss)?;
                restored.insert("shares".into(), ss.len().into());
            }
            "data/settings.json" => {
                // settings are applied in memory; config.toml persistence
                // will follow via the next PUT /api/settings.
                let st: Settings = serde_json::from_slice(data).map_err(jerr)?;
                *s.settings.write().unwrap_or_else(|e| e.into_inner()) = st;
                restored.insert("settings".into(), true.into());
            }
            _ => {}
        }
    }
    Ok(Json(serde_json::json!({
        "files": n_files,
        "restored": restored,
        "config_restored": config_restored,
    })))
}

/// `GET /api/settings/backup` — downloadable ZIP of config + data.
async fn get_backup(State(s): State<AppState>) -> ApiResult<Response> {
    let bytes = build_backup_zip(&s)?;
    let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    Ok(zip_response(bytes, &format!("auris-backup-{ts}.zip")))
}

/// `POST /api/settings/restore` — body = the backup ZIP (application/zip).
async fn post_restore(
    State(s): State<AppState>,
    body: Bytes,
) -> ApiResult<Json<serde_json::Value>> {
    if body.is_empty() {
        return Err(AurisError::other("corps vide (ZIP de sauvegarde attendu)").into());
    }
    restore_from_zip(&s, &body)
}

/// Sends a ZIP to a WebDAV server (PUT, optional Basic auth).
fn webdav_put(
    url: &str,
    bytes: Vec<u8>,
    user: &Option<String>,
    password: &Option<String>,
) -> Result<(), String> {
    let url = auris_core::check_fetch_url(url).map_err(|e| e.to_string())?;
    let mut req = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .redirect(auris_sources::redirect_policy())
        .build()
        .map_err(|e| e.to_string())?
        .put(url)
        .body(bytes);
    if let (Some(u), Some(p)) = (user, password) {
        req = req.basic_auth(u, Some(p));
    }
    let r = req.send().map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("PUT {url} -> {}", r.status()));
    }
    Ok(())
}

/// Fetches a file from a WebDAV server (GET, optional Basic auth).
fn webdav_get(
    url: &str,
    user: &Option<String>,
    password: &Option<String>,
) -> Result<Vec<u8>, String> {
    let url = auris_core::check_fetch_url(url).map_err(|e| e.to_string())?;
    let mut req = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .redirect(auris_sources::redirect_policy())
        .build()
        .map_err(|e| e.to_string())?
        .get(url);
    if let (Some(u), Some(p)) = (user, password) {
        req = req.basic_auth(u, Some(p));
    }
    let r = req.send().map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("GET {url} -> {}", r.status()));
    }
    r.bytes().map(|b| b.to_vec()).map_err(|e| e.to_string())
}

/// `POST /api/settings/backup/webdav` — pushes the backup to a WebDAV folder.
/// Body: `{url: "https://dav.example.com/auris", name?, user?, password?}`.
async fn post_backup_webdav(
    State(s): State<AppState>,
    Json(b): Json<WebdavBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if b.url.trim().is_empty() {
        return Err(AurisError::other("url WebDAV vide").into());
    }
    let bytes = build_backup_zip(&s)?;
    let len = bytes.len();
    let name = b.name.unwrap_or_else(|| {
        format!(
            "auris-backup-{}.zip",
            chrono::Utc::now().format("%Y%m%d-%H%M%S")
        )
    });
    let url = format!("{}/{}", b.url.trim_end_matches('/'), name);
    let (user, password) = (b.user.clone(), b.password.clone());
    let pushed = url.clone();
    tokio::task::spawn_blocking(move || webdav_put(&url, bytes, &user, &password))
        .await
        .map_err(|e| AurisError::other(format!("join webdav: {e}")))?
        .map_err(AurisError::other)?;
    Ok(Json(serde_json::json!({"pushed": pushed, "bytes": len})))
}

/// `POST /api/settings/restore/webdav` — downloads a ZIP from WebDAV and restores it.
/// Body: `{url: "https://dav.example.com/auris/auris-backup-xxx.zip", user?, password?}`.
async fn post_restore_webdav(
    State(s): State<AppState>,
    Json(b): Json<WebdavBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if b.url.trim().is_empty() {
        return Err(AurisError::other("url WebDAV vide").into());
    }
    let (user, password) = (b.user.clone(), b.password.clone());
    let url = b.url.clone();
    let bytes = tokio::task::spawn_blocking(move || webdav_get(&url, &user, &password))
        .await
        .map_err(|e| AurisError::other(format!("join webdav: {e}")))?
        .map_err(AurisError::other)?;
    restore_from_zip(&s, &bytes)
}

// ---------- Last.fm / MusicBrainz (#26) ----------

fn lastfm_client_or_err(s: &AppState, need_session: bool) -> ApiResult<lastfm::LastfmClient> {
    let cfg = lastfm::lastfm_cfg(s);
    if cfg.api_key.trim().is_empty() || cfg.shared_secret.trim().is_empty() {
        return Err(AurisError::other(
            "Last.fm non configuré : api_key + shared_secret requis (Réglages → Last.fm)"
                .to_string(),
        )
        .into());
    }
    if need_session && cfg.session_key.trim().is_empty() {
        return Err(AurisError::other(
            "Last.fm : aucune session — faites « 1. Autoriser » puis « 2. Finaliser la session »"
                .to_string(),
        )
        .into());
    }
    Ok(lastfm::LastfmClient::new(cfg))
}

/// `POST /api/lastfm/test` — checks the config via `user.getInfo`.
async fn post_lastfm_test(State(s): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let c = lastfm_client_or_err(&s, true)?;
    let v = c.user_info().await.map_err(AurisError::other)?;
    let user = v.get("user").cloned().unwrap_or(serde_json::Value::Null);
    Ok(Json(serde_json::json!({
        "ok": true,
        "name": user.get("name").cloned().unwrap_or(serde_json::Value::Null),
        "playcount": user.get("playcount").cloned().unwrap_or(serde_json::Value::Null),
        "url": user.get("url").cloned().unwrap_or(serde_json::Value::Null),
    })))
}

/// `POST /api/listenbrainz/test` — validates the configured ListenBrainz token (#108).
async fn post_listenbrainz_test(State(s): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let cfg = listenbrainz::lb_cfg(&s);
    if cfg.user_token.trim().is_empty() {
        return Err(ApiError::from(AurisError::other(
            "ListenBrainz non configuré : user_token requis (Réglages → ListenBrainz)",
        )));
    }
    let c = listenbrainz::ListenBrainzClient::new(&cfg);
    let user = c.validate_token().await.map_err(AurisError::other)?;
    Ok(Json(serde_json::json!({ "ok": true, "user": user })))
}

/// POST /api/discord/test — Discord IPC handshake with the configured client_id (#115).
async fn post_discord_test(State(s): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let cfg = discord::discord_cfg(&s);
    let r = discord::test(&cfg).await.map_err(AurisError::other)?;
    Ok(Json(r))
}

/// `GET /api/listens/stats?period=7d|30d|365d|all&limit=10` — top listens
/// (tracks / artists / albums) computed from the playback history (#108).
async fn get_listen_stats(
    State(s): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let span_secs: Option<i64> = match q.get("period").map(|p| p.as_str()).unwrap_or("30d") {
        "7d" => Some(7 * 86_400),
        "30d" => Some(30 * 86_400),
        "365d" => Some(365 * 86_400),
        _ => None, // "all"
    };
    let limit = q
        .get("limit")
        .and_then(|l| l.parse::<usize>().ok())
        .unwrap_or(10)
        .clamp(1, 50);
    let cutoff = span_secs.map(|sp| chrono::Utc::now().timestamp() - sp);
    let hist = s.library.history_tracks(1000);

    let mut track_counts: std::collections::BTreeMap<String, (usize, &Track)> =
        std::collections::BTreeMap::new();
    let mut artist_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    let mut album_counts: std::collections::BTreeMap<(String, String), usize> =
        std::collections::BTreeMap::new();
    for (t, at) in &hist {
        if let Some(c) = cutoff
            && *at < c
        {
            continue;
        }
        track_counts
            .entry(t.id.clone())
            .and_modify(|(n, _)| *n += 1)
            .or_insert((1, t));
        if !t.artist.is_empty() {
            *artist_counts.entry(t.artist.clone()).or_insert(0) += 1;
        }
        if !t.album.is_empty() {
            *album_counts
                .entry((t.album.clone(), t.artist.clone()))
                .or_insert(0) += 1;
        }
    }

    let mut top_tracks: Vec<serde_json::Value> = {
        let mut v: Vec<_> = track_counts.into_iter().collect();
        v.sort_by_key(|(_, (n, _))| std::cmp::Reverse(*n));
        v.into_iter()
            .take(limit)
            .map(|(id, (count, t))| {
                let mut m = serde_json::to_value(t).unwrap_or_default();
                if let Some(o) = m.as_object_mut() {
                    o.insert("count".into(), count.into());
                    o.insert("id".into(), id.into());
                }
                m
            })
            .collect()
    };
    let _ = &mut top_tracks;
    let top_artists: Vec<serde_json::Value> = {
        let mut v: Vec<_> = artist_counts.into_iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        v.into_iter()
            .take(limit)
            .map(|(name, count)| serde_json::json!({ "name": name, "count": count }))
            .collect()
    };
    let top_albums: Vec<serde_json::Value> = {
        let mut v: Vec<_> = album_counts.into_iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        v.into_iter()
            .take(limit)
            .map(|((title, artist), count)| {
                serde_json::json!({ "title": title, "artist": artist, "count": count })
            })
            .collect()
    };

    Json(serde_json::json!({
        "period": q.get("period").cloned().unwrap_or_else(|| "30d".into()),
        "total": hist.len(),
        "top_tracks": top_tracks,
        "top_artists": top_artists,
        "top_albums": top_albums,
    }))
}

/// `POST /api/lastfm/token` — starts the authorization flow (auth.getToken).
/// Response: `{token, auth_url}` to open in a browser.
async fn post_lastfm_token(State(s): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let c = lastfm_client_or_err(&s, false)?;
    let token = c.auth_get_token().await.map_err(AurisError::other)?;
    Ok(Json(serde_json::json!({
        "token": token,
        "auth_url": c.auth_url(&token),
    })))
}

#[derive(Deserialize)]
struct LastfmSessionBody {
    token: String,
}

/// `POST /api/lastfm/session` — exchanges an authorized token for a session
/// (`auth.getSession`). The UI then stores `session_key` in settings.
async fn post_lastfm_session(
    State(s): State<AppState>,
    Json(body): Json<LastfmSessionBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let c = lastfm_client_or_err(&s, false)?;
    let (key, name) = c
        .auth_get_session(&body.token)
        .await
        .map_err(AurisError::other)?;
    Ok(Json(serde_json::json!({
        "session_key": key,
        "name": name,
    })))
}

/// ZIP export of a library album (all its tracks).
async fn get_album_export(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let (album, tracks) = s
        .library
        .album(&id)
        .ok_or_else(|| AurisError::AlbumNotFound(id.clone()))?;
    let mut z = ZipWriter::new();
    for t in &tracks {
        let file_name = t.uri.rsplit('/').next().unwrap_or(&t.uri).to_string();
        let name = format!("{} - {}/{}", album.artist, album.title, file_name);
        let reader = s.sources.open_uri(&t.uri).await?;
        z.add_stream(&name, reader, t.size_bytes)
            .map_err(AurisError::Io)?;
    }
    let name = zip_download_name(&format!("{} - {}", album.artist, album.title));
    Ok(zip_response(z.finish(), &name))
}

// ---------- playlists ----------

async fn get_playlists(State(s): State<AppState>) -> Json<Vec<serde_json::Value>> {
    // Enriched with `track_count`: for a smart playlist (#98), the count is
    // the dynamically evaluated one (otherwise `track_ids.len()`).
    let mut out = Vec::new();
    for p in s.library.playlists() {
        let mut v = serde_json::to_value(&p).unwrap_or_default();
        if let Some(obj) = v.as_object_mut() {
            let n = match &p.rules {
                Some(r) => s.library.eval_smart(r).len(),
                None => p.track_ids.len(),
            };
            obj.insert("track_count".into(), n.into());
        }
        out.push(v);
    }
    Json(out)
}

async fn post_playlist(
    State(s): State<AppState>,
    Json(b): Json<PlaylistBody>,
) -> ApiResult<Json<Playlist>> {
    if let Some(rules) = b.rules {
        let p = s.library.create_smart_playlist(&b.name, rules)?;
        return Ok(Json(p));
    }
    let ids = if let Some(uri) = b.uri {
        // creation from Browse: file or folder (recursive)
        resolve_uri_tracks(&s, &uri, &None)
            .await?
            .iter()
            .map(|t| t.id.clone())
            .collect()
    } else if let Some(ids) = b.track_ids {
        ids
    } else {
        // saving the queue: out-of-scan tracks are indexed there
        let queue = s.engine.state().queue;
        for t in &queue {
            s.library.upsert_track(t)?;
        }
        queue.iter().map(|t| t.id.clone()).collect()
    };
    let p = s.library.create_playlist(&b.name, ids)?;
    Ok(Json(p))
}

/// Resolves a URI (file or folder) into recordable tracks: folder ->
/// all its audio files (recursive), file -> library track or
/// track created on the fly. Tracks are upserted into the library.
async fn resolve_uri_tracks(
    s: &AppState,
    uri: &str,
    title: &Option<String>,
) -> ApiResult<Vec<Track>> {
    let mut tracks: Vec<Track> = Vec::new();
    let sources = s.sources.clone();
    let uri_stat = uri.to_string();
    let handle = tokio::runtime::Handle::current();
    let is_dir = offload_io(move || handle.block_on(sources.stat(&uri_stat)).map(|e| e.is_dir))
        .await
        .unwrap_or(false);
    if is_dir {
        tracks = browse_tracks_offload(&s.sources, uri).await?;
    }
    if tracks.is_empty() {
        if let Some(t) = s.library.get_by_uri(uri) {
            tracks = vec![t];
        } else {
            let source_id = auris_sources::parse_src_uri(uri)
                .map(|(id, _)| id)
                .unwrap_or_default();
            let mut t = Track::new(uri.to_string(), source_id);
            t.title = display_title(uri, title);
            t.finalize_keys();
            tracks = vec![t];
        }
    }
    for t in &tracks {
        let _ = s.library.upsert_track(t);
    }
    Ok(tracks)
}

async fn get_playlist(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let (p, tracks) = s
        .library
        .playlist(&id)
        .ok_or_else(|| AurisError::other(format!("playlist introuvable: {id}")))?;
    Ok(Json(serde_json::json!({ "playlist": p, "tracks": tracks })))
}

async fn delete_playlist(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    if !s.library.delete_playlist(&id)? {
        return Err(AurisError::other(format!("playlist introuvable: {id}")).into());
    }
    Ok(Json(serde_json::json!({ "removed": id })))
}

/// `PATCH /api/playlists/{id}` — renames and/or replaces the rules of a smart
/// playlist (#98). `rules: null` switches the list back to static.
async fn patch_playlist(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<PlaylistPatchBody>,
) -> ApiResult<Json<Playlist>> {
    let p = s
        .library
        .update_playlist(&id, b.name.as_deref(), b.rules, b.track_ids)?
        .ok_or_else(|| AurisError::other(format!("playlist introuvable: {id}")))?;
    Ok(Json(p))
}

// ---------- share links (v0.6) ----------

#[derive(Deserialize)]
struct ShareBody {
    kind: ShareKind,
    /// ID of the resource (track / album / playlist).
    id: String,
    /// Seconds before expiration; absent = permanent.
    expires_in_secs: Option<i64>,
}

fn share_json(s: &ShareLink) -> serde_json::Value {
    let mut v = serde_json::to_value(s).unwrap_or_default();
    v["url"] = serde_json::json!(format!("/share/{}", s.token));
    v
}

fn share_not_found(token: &str) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({ "error": format!("lien de partage introuvable ou expire: {token}") })),
    )
        .into_response()
}

async fn get_shares(State(s): State<AppState>) -> Json<Vec<serde_json::Value>> {
    Json(s.library.shares().iter().map(share_json).collect())
}

async fn post_share(
    State(s): State<AppState>,
    Json(b): Json<ShareBody>,
) -> ApiResult<(StatusCode, Json<serde_json::Value>)> {
    // the resource must exist; its title is frozen in the link
    let title = match b.kind {
        ShareKind::Track => {
            s.library
                .track(&b.id)
                .ok_or_else(|| AurisError::TrackNotFound(b.id.clone()))?
                .title
        }
        ShareKind::Album => {
            s.library
                .album(&b.id)
                .ok_or_else(|| AurisError::AlbumNotFound(b.id.clone()))?
                .0
                .title
        }
        ShareKind::Playlist => {
            s.library
                .playlist(&b.id)
                .ok_or_else(|| AurisError::other(format!("playlist introuvable: {}", b.id)))?
                .0
                .name
        }
    };
    let share = s
        .library
        .create_share(b.kind, &b.id, &title, b.expires_in_secs)?;
    Ok((StatusCode::CREATED, Json(share_json(&share))))
}

async fn delete_share(State(s): State<AppState>, Path(token): Path<String>) -> Response {
    match s.library.delete_share(&token) {
        Ok(true) => (
            StatusCode::OK,
            Json(serde_json::json!({ "ok": true, "removed": token })),
        )
            .into_response(),
        Ok(false) => share_not_found(&token),
        Err(e) => ApiError(e).into_response(),
    }
}

/// Resolved tracks of a link (single track, album or playlist).
fn share_tracks(s: &AppState, share: &ShareLink) -> Result<Vec<Track>, AurisError> {
    match share.kind {
        ShareKind::Track => {
            Ok(vec![s.library.track(&share.id).ok_or_else(|| {
                AurisError::TrackNotFound(share.id.clone())
            })?])
        }
        ShareKind::Album => Ok(s
            .library
            .album(&share.id)
            .ok_or_else(|| AurisError::AlbumNotFound(share.id.clone()))?
            .1),
        ShareKind::Playlist => Ok(s
            .library
            .playlist(&share.id)
            .ok_or_else(|| AurisError::other(format!("playlist introuvable: {}", share.id)))?
            .1),
    }
}

fn stream_url(share: &ShareLink, track_id: &str) -> String {
    match share.kind {
        ShareKind::Track => format!("/share/{}/stream", share.token),
        _ => format!("/share/{}/stream/{}", share.token, track_id),
    }
}

fn share_payload(s: &AppState, share: &ShareLink) -> Result<serde_json::Value, AurisError> {
    let tracks = share_tracks(s, share)?;
    let items: Vec<serde_json::Value> = tracks
        .iter()
        .map(|t| {
            serde_json::json!({
                "id": t.id,
                "title": t.title,
                "artist": t.artist,
                "album": t.album,
                "duration_secs": t.duration_secs,
                "cover_url": cover_url(s, t.has_cover.then_some(&t.id)),
                "stream_url": stream_url(share, &t.id),
            })
        })
        .collect();
    Ok(serde_json::json!({
        "kind": share.kind,
        "title": share.title,
        "created_at": share.created_at,
        "expires_at": share.expires_at,
        "cover_url": cover_url(s, tracks.iter().find(|t| t.has_cover).map(|t| &t.id)),
        "tracks": items,
    }))
}

/// Public JSON of a share link (no authentication, like the HTML page).
async fn public_share(State(s): State<AppState>, Path(token): Path<String>) -> Response {
    let Some(share) = s.library.share(&token) else {
        return share_not_found(&token);
    };
    match share_payload(&s, &share) {
        Ok(v) => Json(v).into_response(),
        Err(e) => ApiError(e).into_response(),
    }
}

/// Reads a track's audio file into memory (reasonably sized tracks).
pub(crate) async fn stream_track_bytes(s: &AppState, t: &Track) -> Result<Vec<u8>, AurisError> {
    let mut reader = s.sources.open_uri(&t.uri).await?;
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut buf).map_err(AurisError::Io)?;
    Ok(buf)
}

fn stream_response(uri: &str, bytes: Vec<u8>) -> Response {
    let ct = audio_content_type(uri);
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, ct),
            (header::CONTENT_LENGTH, bytes.len().to_string().as_str()),
        ],
        bytes,
    )
        .into_response()
}

/// Audio stream of a "track" link: `/share/<token>/stream`.
async fn share_stream(State(s): State<AppState>, Path(token): Path<String>) -> Response {
    let Some(share) = s.library.share(&token) else {
        return share_not_found(&token);
    };
    if share.kind != ShareKind::Track {
        return ApiError(AurisError::other(
            "ce lien ne partage pas une piste seule".to_string(),
        ))
        .into_response();
    }
    let Some(t) = s.library.track(&share.id) else {
        return share_not_found(&token);
    };
    match stream_track_bytes(&s, &t).await {
        Ok(bytes) => stream_response(&t.uri, bytes),
        Err(e) => ApiError(e).into_response(),
    }
}

/// Audio stream of a track of an "album"/"playlist" link: `/share/<token>/stream/<track_id>`.
async fn share_stream_track(
    State(s): State<AppState>,
    Path((token, track_id)): Path<(String, String)>,
) -> Response {
    let Some(share) = s.library.share(&token) else {
        return share_not_found(&token);
    };
    // a "track" link is only served by /share/<token>/stream
    if share.kind == ShareKind::Track {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "piste hors du partage" })),
        )
            .into_response();
    }
    let tracks = match share_tracks(&s, &share) {
        Ok(t) => t,
        Err(e) => return ApiError(e).into_response(),
    };
    let Some(t) = tracks.into_iter().find(|t| t.id == track_id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "piste hors du partage" })),
        )
            .into_response();
    };
    match stream_track_bytes(&s, &t).await {
        Ok(bytes) => stream_response(&t.uri, bytes),
        Err(e) => ApiError(e).into_response(),
    }
}

/// Nova-style public mini-page (dark, green accent) for a share link.
async fn share_page(State(s): State<AppState>, Path(token): Path<String>) -> Response {
    let Some(share) = s.library.share(&token) else {
        return share_not_found(&token);
    };
    let payload = match share_payload(&s, &share) {
        Ok(v) => v,
        Err(e) => return ApiError(e).into_response(),
    };
    let title = html_escape(&share.title);
    let kind_label = match share.kind {
        ShareKind::Track => "Piste",
        ShareKind::Album => "Album",
        ShareKind::Playlist => "Playlist",
    };
    let cover = payload["cover_url"]
        .as_str()
        .map(|c| format!("<img class=\"cover\" src=\"{}\" alt=\"\">", html_escape(c)))
        .unwrap_or_default();
    let player = if share.kind == ShareKind::Track {
        let src = format!("/share/{}/stream", share.token);
        format!("<audio controls preload=\"none\" src=\"{src}\"></audio>")
    } else {
        let items: String = payload["tracks"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .enumerate()
                    .map(|(i, t)| {
                        format!(
                            "<li><button data-src=\"{}\">{}. {} — {}</button></li>",
                            html_escape(t["stream_url"].as_str().unwrap_or("")),
                            i + 1,
                            html_escape(t["title"].as_str().unwrap_or("?")),
                            html_escape(t["artist"].as_str().unwrap_or("?")),
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default();
        format!(
            "<audio controls preload=\"none\" id=\"a\"></audio><ol class=\"tracks\">{items}</ol>
<script>var a=document.getElementById('a');document.querySelectorAll('.tracks button').forEach(function(b){{b.onclick=function(){{a.src=b.dataset.src;a.play();}};}});</script>"
        )
    };
    let html = format!(
        "<!doctype html><html lang=\"fr\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title} — Auris</title><style>
body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#0a0a0a;color:#f5f5f5;font-family:-apple-system,'Segoe UI',Roboto,sans-serif}}
.card{{background:#161616;border:1px solid #262626;border-radius:16px;padding:32px;max-width:520px;width:92%;box-shadow:0 12px 40px rgba(0,0,0,.5)}}
.cover{{width:100%;border-radius:12px;margin-bottom:16px}}
h1{{font-size:22px;margin:0 0 4px}}
.kind{{color:#D4AF37;font-size:12px;text-transform:uppercase;letter-spacing:.12em;margin-bottom:16px}}
audio{{width:100%;margin:8px 0 16px}}
ol.tracks{{margin:0;padding-left:0;list-style:none;max-height:300px;overflow:auto}}
ol.tracks li{{margin:2px 0}}
ol.tracks button{{width:100%;text-align:left;background:#1f1f1f;color:#f5f5f5;border:1px solid #2a2a2a;border-radius:8px;padding:10px 12px;cursor:pointer;font-size:14px}}
ol.tracks button:hover{{border-color:#D4AF37}}
footer{{margin-top:16px;color:#888;font-size:12px;text-align:center}}
</style></head><body><main class=\"card\">{cover}<h1>{title}</h1><div class=\"kind\">{kind_label} partagée avec Auris</div>{player}<footer>Partagé depuis Auris — lecteur audiophile open source (AGPL-3.0)</footer></main></body></html>"
    );
    html_response(html.into_bytes())
}

async fn post_playlist_play(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    let (_, tracks) = s
        .library
        .playlist(&id)
        .ok_or_else(|| AurisError::other(format!("playlist introuvable: {id}")))?;
    if tracks.is_empty() {
        return Err(AurisError::other("playlist vide".to_string()).into());
    }
    s.engine.play_queue(tracks, 0);
    Ok(Json(s.engine.state()))
}

/// Adds a URI (file or folder, played recursively) to a playlist.
async fn post_playlist_add(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<QueueAddBody>,
) -> ApiResult<Json<serde_json::Value>> {
    // Resolves the uri into tracks: folder -> all its audio files (recursive),
    // file -> the track (created/recorded if out of scan).
    let tracks = resolve_uri_tracks(&s, &b.uri, &b.title).await?;
    let ids = tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
    let p = s
        .library
        .add_to_playlist(&id, ids.clone())
        .map_err(ApiError)?
        .ok_or_else(|| AurisError::other(format!("playlist introuvable: {id}")))?;
    Ok(Json(serde_json::json!({
        "playlist": p,
        "added": ids.len(),
    })))
}

async fn get_devices(State(s): State<AppState>) -> Json<Vec<auris_core::AudioDeviceInfo>> {
    Json(s.list_devices())
}

/// Available audio (capture) inputs — line-in source #75.
async fn get_input_devices() -> Json<serde_json::Value> {
    Json(serde_json::json!(
        auris_sources::linein::input_devices()
            .into_iter()
            .map(|(name, is_default)| serde_json::json!({ "name": name, "is_default": is_default }))
            .collect::<Vec<_>>()
    ))
}
async fn post_device(
    State(s): State<AppState>,
    Json(b): Json<DeviceBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    // Validates the name against the real device list: an unknown name
    // (unplugged DAC, typo) -> 400 with the list of known names.
    let resolved = auris_player::resolve_device_name(&s.list_devices(), b.name.as_deref())
        .map_err(ApiError)?;
    s.engine.select_device(resolved.clone());
    // Choosing a DAC = local playback on it; we persist it for the next
    // startup (otherwise the output would follow the Windows default on restart).
    s.persist_player(resolved, OutputMode::Local);
    Ok(Json(s.engine.state()))
}

// ---------- DoP / WASAPI (Windows): DAC status + setting from the UI ----------

#[derive(Serialize)]
struct DopDeviceStatus {
    name: String,
    /// Live endpoint mix format (what the engine currently delivers).
    mix: Option<wasapi_dop::MixFormat>,
    /// Persisted Default Format (registry): will be adopted on next
    /// DAC replug / audio service restart.
    default_format: Option<wasapi_dop::MixFormat>,
}

#[derive(Serialize)]
struct DopStatus {
    windows: bool,
    current_device: Option<String>,
    devices: Vec<DopDeviceStatus>,
    /// Does the current device accept at least one WASAPI exclusive format?
    exclusive_supported: bool,
    /// Requested exclusive mode (config) — applied to the next stream.
    exclusive_enabled: bool,
}

async fn get_dop_status(State(s): State<AppState>) -> Json<DopStatus> {
    let current_device = s.engine.state().audio_device;
    let devices = wasapi_dop::all_mix_formats()
        .into_iter()
        .map(|(name, mix)| DopDeviceStatus {
            default_format: wasapi_dop::device_default_format(Some(&name)),
            mix: Some(mix),
            name,
        })
        .collect();
    let exclusive_supported = wasapi_exclusive::probe_any(current_device.as_deref());
    let exclusive_enabled = s.engine.exclusive_enabled();
    Json(DopStatus {
        windows: cfg!(target_os = "windows"),
        current_device,
        devices,
        exclusive_supported,
        exclusive_enabled,
    })
}

#[derive(Deserialize)]
struct DopSetupBody {
    device: Option<String>,
    rate: u32,
}

#[derive(Serialize)]
struct DopSetupResp {
    ok: bool,
    applied: bool,
    rate: u32,
    device: Option<String>,
    mix: Option<wasapi_dop::MixFormat>,
    message: String,
}

#[derive(Deserialize)]
struct ExclusiveBody {
    enabled: bool,
}

/// Enables/disables WASAPI exclusive mode (bit-perfect) and persists it.
async fn post_exclusive(
    State(s): State<AppState>,
    Json(b): Json<ExclusiveBody>,
) -> ApiResult<Json<serde_json::Value>> {
    s.engine.set_exclusive(b.enabled);
    if let Some(sink) = &s.exclusive_sink {
        sink(b.enabled);
    }
    Ok(Json(
        serde_json::json!({ "ok": true, "enabled": b.enabled }),
    ))
}

async fn post_dop_setup(
    State(s): State<AppState>,
    Json(b): Json<DopSetupBody>,
) -> Json<DopSetupResp> {
    let device = b.device.or_else(|| s.engine.state().audio_device);
    let name = device.as_deref();
    match wasapi_dop::ensure_dop_carrier(name, b.rate) {
        Ok(applied) => {
            let mix = wasapi_dop::device_mix_format(name);
            let message = if applied {
                format!(
                    "Default Format écrit en 24 bits / {} Hz — rebranchez le DAC USB ou redémarrez le service Audio Windows pour l'appliquer.",
                    b.rate
                )
            } else {
                format!(
                    "Default Format déjà en 24 bits / {} Hz (mix actuel : {}).",
                    b.rate,
                    mix.map(|m| m.to_string())
                        .unwrap_or_else(|| "inconnu".into())
                )
            };
            Json(DopSetupResp {
                ok: true,
                applied,
                rate: b.rate,
                device,
                mix,
                message,
            })
        }
        Err(e) => Json(DopSetupResp {
            ok: false,
            applied: false,
            rate: b.rate,
            device,
            mix: None,
            message: e,
        }),
    }
}

/// Restarts the Windows Audio service elevated (UAC) to apply
/// the persisted Default Format immediately, without replugging the DAC.
async fn post_restart_audio() -> Json<serde_json::Value> {
    match wasapi_dop::restart_audio_service() {
        Ok(message) => Json(serde_json::json!({ "ok": true, "message": message })),
        Err(e) => Json(serde_json::json!({ "ok": false, "message": e })),
    }
}

async fn get_system_info(State(s): State<AppState>) -> Json<SystemInfo> {
    let st = s.engine.state();
    Json(SystemInfo {
        name: "Auris",
        version: env!("CARGO_PKG_VERSION"),
        git: env!("AURIS_GIT_DESCRIBE"),
        build_time: build_time_string(),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        uptime_secs: chrono::Utc::now().timestamp() - s.started_at,
        track_count: s.library.track_count(),
        source_count: s.sources.list().len(),
        audio_device: st.audio_device,
    })
}

#[derive(Debug, Deserialize)]
pub struct UpdateQuery {
    /// Force a fresh GitHub check even when a cached `last_check` exists (#402).
    #[serde(default)]
    pub refresh: bool,
}

async fn get_update(
    State(s): State<AppState>,
    Query(q): Query<UpdateQuery>,
) -> Json<serde_json::Value> {
    // #402: `?refresh=true` forces a fresh check (UI "Check for updates" button);
    // without it the cached `last_check` is served (background polling stays cheap).
    if !q.refresh
        && let Some(i) = s.updater.last_check()
    {
        return Json(serde_json::to_value(i).unwrap_or_default());
    }
    let updater = s.updater.clone();
    // #309: check_lenient never fails — a check error becomes a well-formed
    // UpdateInfo with the `error` field set (never "vundefined" in the UI).
    let res = tokio::task::spawn_blocking(move || updater.check_lenient()).await;
    let info = match res {
        Ok(i) => i,
        Err(e) => auris_core::UpdateInfo::errored(
            s.updater.config.current_version.clone(),
            s.updater.channel().as_str(),
            format!("{e}"),
        ),
    };
    Json(serde_json::to_value(info).unwrap_or_default())
}

/// POST /api/system/update/channel — switch the update channel at runtime
/// and persist it to config.toml (#309).
async fn post_update_channel(
    State(s): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let ch = auris_updater::UpdateChannel::parse(body["channel"].as_str().unwrap_or(""));
    s.updater.set_channel(ch);
    if let Some(sink) = &s.channel_sink {
        sink(ch.as_str().to_string());
    }
    Json(serde_json::json!({ "ok": true, "channel": ch.as_str() }))
}

/// POST /api/system/update/restart — restart the auris service after an
/// install (#309): privileged helper on system installs, else systemctl.
async fn post_update_restart(State(s): State<AppState>) -> Json<serde_json::Value> {
    let updater = s.updater.clone();
    let res = tokio::task::spawn_blocking(move || updater.restart_service()).await;
    match res {
        Ok(Ok(m)) => Json(serde_json::json!({ "ok": true, "message": m })),
        Ok(Err(e)) => Json(serde_json::json!({ "ok": false, "message": format!("{e:#}") })),
        Err(e) => Json(serde_json::json!({ "ok": false, "message": e.to_string() })),
    }
}

async fn post_update(State(s): State<AppState>) -> Json<serde_json::Value> {
    let updater = s.updater.clone();
    let res = tokio::task::spawn_blocking(move || updater.update()).await;
    match res {
        Ok(Ok(i)) => {
            Json(serde_json::json!({ "updated": true, "info": i, "restart_required": true }))
        }
        Ok(Err(e)) => Json(serde_json::json!({ "updated": false, "error": format!("{e:#}") })),
        Err(e) => Json(serde_json::json!({ "updated": false, "error": format!("{e:#}") })),
    }
}

// ---------- Settings (Nova-style Settings menu) ----------

async fn get_settings(State(s): State<AppState>) -> Json<Settings> {
    // the access token is never exposed in clear text (#97)
    Json(auth::mask_token_out(s.settings.read().unwrap().clone()))
}

/// Alarm state (sleep timer / wake-up) for the UI.
#[derive(Serialize)]
struct AlarmsInfo {
    /// Current timer setting (minutes), if active.
    sleep_timer: Option<u32>,
    /// Seconds remaining before auto-pause, if armed.
    sleep_remaining_secs: Option<i64>,
    /// Wake-up time "HH:MM", if active.
    wake_time: Option<String>,
}

async fn get_alarms(State(s): State<AppState>) -> Json<AlarmsInfo> {
    let (timer, wake) = {
        let r = s.settings.read().unwrap();
        (r.playback.sleep_timer, r.playback.wake_time.clone())
    };
    let now = chrono::Utc::now().timestamp();
    let remaining = s
        .alarms
        .lock()
        .unwrap()
        .sleep_deadline()
        .map(|d| (d - now).max(0));
    Json(AlarmsInfo {
        sleep_timer: timer,
        sleep_remaining_secs: remaining,
        wake_time: wake,
    })
}

async fn put_settings(
    State(s): State<AppState>,
    Json(new): Json<Settings>,
) -> ApiResult<Json<Settings>> {
    // access token (#97): "********" = unchanged, "" = removal
    let old_token = s.settings.read().unwrap().system.access_token.clone();
    let mut new = auth::normalize_token_in(new, old_token);
    if let Err(e) = new.validate() {
        return Err(ApiError(AurisError::other(format!(
            "réglages invalides: {e}"
        ))));
    }
    new.system.device_name = new.system.device_name.trim().to_string();
    // the CamillaDSP bridge (#82) only changes if the section changed (otherwise we would
    // re-probe the instance on every settings save)
    let camilla_changed = {
        let old = s.settings.read().unwrap();
        old.camilla != new.camilla
    };
    {
        let mut w = s.settings.write().unwrap();
        *w = new.clone();
    }
    s.sources
        .set_stream_cache_enabled(new.playback.stream_cache_enabled);
    // applied live to the engine (max volume, curve, bit-perfect mode)
    s.engine.apply_playback(&new.playback);
    if camilla_changed {
        s.engine.apply_camilla(&new.camilla);
    }
    // the MusicBrainz cache depends on settings (api_url): invalidate it (#26)
    lastfm::mb_cache_reset(&s);
    s.persist_settings();
    Ok(Json(new))
}

/// `PUT /api/settings/modules` (#155) — updates the core module toggles
/// (Flow, Automix, Sing, Cover Flow, AI badge, Rich Presence, offline),
/// validates the whole settings, persists config.toml and applies live.
async fn put_modules(
    State(s): State<AppState>,
    Json(new): Json<ModulesSettings>,
) -> ApiResult<Json<ModulesSettings>> {
    {
        let mut w = s.settings.write().unwrap();
        w.modules = new.clone();
        if let Err(e) = w.validate() {
            return Err(ApiError(AurisError::other(format!(
                "réglages invalides: {e}"
            ))));
        }
    }
    // applied live: the in-memory settings are already updated, every API
    // consumer and the UI see the new toggles immediately
    s.persist_settings();
    Ok(Json(new))
}

// ---------- Advanced system ----------

#[derive(Serialize)]
struct StorageInfo {
    data_dir: String,
    used_bytes: u64,
    total_bytes: u64,
    free_bytes: u64,
}

async fn get_storage(State(s): State<AppState>) -> Json<StorageInfo> {
    let used: u64 = walkdir::WalkDir::new(&s.data_dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.metadata().map(|m| m.len()).unwrap_or(0))
        .sum();
    Json(StorageInfo {
        data_dir: s.data_dir.display().to_string(),
        used_bytes: used,
        total_bytes: fs2::total_space(&s.data_dir).unwrap_or(0),
        free_bytes: fs2::available_space(&s.data_dir).unwrap_or(0),
    })
}

async fn get_logs(State(s): State<AppState>) -> Response {
    match &s.log_path {
        Some(p) if p.exists() => {
            let content = std::fs::read_to_string(p).unwrap_or_default();
            // strips ANSI sequences (colors) for a clean display in the UI
            let clean = strip_ansi(&content);
            let tail: Vec<&str> = clean.lines().rev().take(400).collect();
            let body = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
            ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], body).into_response()
        }
        _ => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "journalisation fichier inactive" })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct ResetBody {
    confirm: String,
}

/// Factory reset: deletes the library (sled tracks + playlists),
/// resets sources and settings to zero. The network config (port/host) is
/// kept. A restart is recommended afterwards.
async fn post_reset(
    State(s): State<AppState>,
    Json(b): Json<ResetBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if b.confirm != "RESET" {
        return Err(ApiError(AurisError::other(
            "confirmation requise: envoyer {\"confirm\": \"RESET\"}",
        )));
    }
    let lib = s.data_dir.join("library");
    if lib.exists() {
        std::fs::remove_dir_all(&lib)
            .map_err(|e| ApiError(AurisError::other(format!("reset: {e}"))))?;
    }
    // sources emptied + default settings, persisted via the sinks
    if let Some(sink) = &s.sources_sink {
        sink(Vec::new());
    }
    {
        let mut w = s.settings.write().unwrap();
        *w = Settings::default();
    }
    s.sources
        .set_stream_cache_enabled(Settings::default().playback.stream_cache_enabled);
    s.persist_settings();
    s.engine.apply_playback(&Settings::default().playback);
    Ok(Json(serde_json::json!({
        "ok": true,
        "restart_recommended": true,
        "note": "bibliothèque, playlists, liens de partage, sources et réglages remis à zéro"
    })))
}

type PowerResult = Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)>;

async fn post_reboot(State(s): State<AppState>) -> PowerResult {
    power(s, PowerAction::Reboot).await
}

async fn post_shutdown(State(s): State<AppState>) -> PowerResult {
    power(s, PowerAction::Shutdown).await
}

async fn power(s: AppState, action: PowerAction) -> PowerResult {
    if !s.power_control {
        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "redémarrer/éteindre est désactivé : passer `power_control = true` dans config.toml"
            })),
        ));
    }
    if let Some(ops) = &s.power_ops {
        ops(action);
    } else {
        real_power(action);
    }
    let name = match action {
        PowerAction::Reboot => "reboot",
        PowerAction::Shutdown => "shutdown",
    };
    Ok(Json(serde_json::json!({ "ok": true, "action": name })))
}

/// Launches the real OS power command (detached).
fn real_power(action: PowerAction) {
    #[cfg(unix)]
    {
        let (prog, args): (&str, &[&str]) = match action {
            PowerAction::Reboot => ("reboot", &[]),
            PowerAction::Shutdown => ("shutdown", &["-h", "now"]),
        };
        let _ = std::process::Command::new(prog).args(args).spawn();
    }
    #[cfg(windows)]
    {
        let args: &[&str] = match action {
            PowerAction::Reboot => &["/r", "/t", "0"],
            PowerAction::Shutdown => &["/s", "/t", "0"],
        };
        let _ = std::process::Command::new("shutdown").args(args).spawn();
    }
}

// ---------- "Play here": browser output ----------

#[derive(Deserialize)]
struct OutputBody {
    mode: OutputMode,
}

async fn post_output(
    State(s): State<AppState>,
    Json(b): Json<OutputBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.set_output_mode(b.mode);
    let device = s.engine.state().audio_device;
    s.persist_player(device, b.mode);
    Json(s.engine.state())
}

async fn ws_audio_handler(ws: WebSocketUpgrade, State(s): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| handle_ws_audio(socket, s))
}

/// "Play here" binary stream: 1st text frame = JSON spec, then PCM f32 LE.
async fn handle_ws_audio(socket: axum::extract::ws::WebSocket, s: AppState) {
    use axum::extract::ws::Message;
    let (mut tx, mut rx) = socket.split();
    let mut frames = s.engine.browser_tx.subscribe();
    // current state on connect
    let st = s.engine.state();
    let hello = serde_json::json!({
        "type": "audio_mode",
        "mode": st.output_mode,
        "status": st.status,
    });
    let _ = tx.send(Message::Text(hello.to_string().into())).await;
    if let Some((rate, channels)) = s.engine.browser_spec() {
        let spec =
            serde_json::json!({ "type": "audio_spec", "sample_rate": rate, "channels": channels });
        let _ = tx.send(Message::Text(spec.to_string().into())).await;
    }
    let send_task = tokio::spawn(async move {
        loop {
            match frames.recv().await {
                Ok(auris_core::BrowserFrame::Spec { rate, channels }) => {
                    let m = serde_json::json!({ "type": "audio_spec", "sample_rate": rate, "channels": channels });
                    if tx.send(Message::Text(m.to_string().into())).await.is_err() {
                        break;
                    }
                }
                Ok(auris_core::BrowserFrame::Pcm(samples)) => {
                    let mut bytes = Vec::with_capacity(samples.len() * 4);
                    for s in samples.iter() {
                        bytes.extend_from_slice(&s.to_le_bytes());
                    }
                    if tx.send(Message::Binary(bytes.into())).await.is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    let m = serde_json::json!({ "type": "audio_lag", "skipped": n });
                    let _ = tx.send(Message::Text(m.to_string().into())).await;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    while let Some(msg) = rx.next().await {
        match msg {
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    send_task.abort();
}

// ---------- WebSocket ----------

async fn ws_handler(ws: WebSocketUpgrade, State(s): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| handle_ws(socket, s))
}

async fn handle_ws(socket: axum::extract::ws::WebSocket, s: AppState) {
    let (mut tx, mut rx) = socket.split();
    let mut events = s.engine.events.subscribe();
    // send the current state immediately
    let initial = WsEvent::state(&s.engine.state());
    let _ = tx
        .send(axum::extract::ws::Message::Text(
            serde_json::to_string(&initial).unwrap_or_default().into(),
        ))
        .await;
    let send_task = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(ev) => {
                    let msg = axum::extract::ws::Message::Text(
                        serde_json::to_string(&ev).unwrap_or_default().into(),
                    );
                    if tx.send(msg).await.is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    // reads (ping/pong + closes); incoming commands are ignored for now
    while let Some(msg) = rx.next().await {
        match msg {
            Ok(axum::extract::ws::Message::Close(_)) => break,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    send_task.abort();
}

// ---------- embedded UI ----------

async fn index_html() -> Response {
    match UiAssets::get("index.html") {
        Some(f) => html_response(f.data.into_owned()),
        None => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            "<html><body><h1>Auris</h1><p>UI non compilee: lancez <code>npm run build</code> dans ui/ puis recompilez.</p></body></html>",
        )
            .into_response(),
    }
}

async fn static_asset(Path(path): Path<String>, uri: Uri) -> Response {
    let p = path.trim_start_matches('/');
    if let Some(f) = UiAssets::get(p) {
        let mime = mime_guess::from_path(p).first_or_octet_stream().to_string();
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime.as_str())],
            f.data.into_owned(),
        )
            .into_response();
    }
    // fallback SPA
    if !p.contains('.')
        && let Some(f) = UiAssets::get("index.html")
    {
        return html_response(f.data.into_owned());
    }
    let _ = uri;
    (StatusCode::NOT_FOUND, "not found").into_response()
}

fn html_response(bytes: Vec<u8>) -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        bytes,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_body_to_optionnel_464() {
        // legacy `dir` alone (#117) is still accepted
        let b: MoveBody = serde_urlencoded::from_str("dir=-1").unwrap();
        assert_eq!(b.dir, Some(-1));
        assert!(b.to.is_none());
        // to = index cible du drag & drop (#464), prioritaire sur dir
        let b: MoveBody = serde_urlencoded::from_str("to=2").unwrap();
        assert_eq!(b.to, Some(2));
        assert!(b.dir.is_none());
        let b: MoveBody = serde_urlencoded::from_str("dir=1&to=0").unwrap();
        assert_eq!(b.dir, Some(1));
        assert_eq!(b.to, Some(0));
    }

    #[test]
    fn update_query_refresh_default_false_402() {
        let q: UpdateQuery = serde_urlencoded::from_str("").unwrap();
        assert!(!q.refresh);
        let q: UpdateQuery = serde_urlencoded::from_str("refresh=true").unwrap();
        assert!(q.refresh);
    }

    fn entry(uri: &str) -> auris_core::BrowseEntry {
        auris_core::BrowseEntry {
            name: "x".into(),
            uri: uri.into(),
            is_dir: true,
            size: None,
            format: None,
            is_audio: false,
        }
    }

    #[test]
    fn sources_group_filtre_par_source_186() {
        let items = vec![
            entry("src://archive/Metallica/Ride"),
            entry("src://qobuz/track/123"),
            entry("upnp://192.168.1.5:8200/0/1"),
        ];
        // no filter: everything passes
        assert_eq!(sources_group_filtered(items.clone(), None).len(), 3);
        assert_eq!(sources_group_filtered(items.clone(), Some("")).len(), 3);
        // with filter: only the targeted source (non-src:// URIs excluded)
        let out = sources_group_filtered(items.clone(), Some("archive"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].uri, "src://archive/Metallica/Ride");
        // percent-encoding decoded at parse time: same source
        let out = sources_group_filtered(
            vec![entry("src://archive/Metallica%20Ride")],
            Some("archive"),
        );
        assert_eq!(out.len(), 1);
        // unknown source: nothing
        assert!(sources_group_filtered(items, Some("nas")).is_empty());
    }

    #[test]
    fn ensure_scannable_source_463() {
        let local = Source::new_local("musique", "/music");
        assert!(ensure_scannable_source(&local).is_ok());
        let usb = Source::new_usb("cle", "/media/usb");
        assert!(ensure_scannable_source(&usb).is_ok());
        let upnp = Source::new_upnp("ds", "http://nas:8200/");
        assert!(ensure_scannable_source(&upnp).is_ok());
        // streaming / live kinds are rejected with a 400 ApiError
        let radio = Source::new_radio("FIP", "http://x");
        assert!(ensure_scannable_source(&radio).is_err());
        let linein = Source {
            id: "l".into(),
            name: "line".into(),
            kind: auris_core::SourceKind::LineIn { device: None },
            enabled: true,
        };
        assert!(ensure_scannable_source(&linein).is_err());
    }
}
