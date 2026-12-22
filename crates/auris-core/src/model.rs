//! Data models: albums, sources, playlists, player state.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::lyrics::{StreamTrack, parse_icy_title};
use crate::{AudioFormat, BrowseEntry, Track};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Album {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub year: Option<u32>,
    pub cover_track_id: Option<String>,
    pub track_count: usize,
    pub duration_secs: f64,
    /// Album credits aggregated from tracks (#73) — `default` for the
    /// older sled indexes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copyright: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artist {
    pub id: String,
    pub name: String,
    pub album_count: usize,
    /// Track with a cover used as illustration (artists view in circles, #100) —
    /// `default` for the older sled indexes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_track_id: Option<String>,
}

/// "Genre" facet for the Nova-style home screen (aggregated from track tags).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenreFacet {
    pub name: String,
    pub track_count: usize,
    pub album_count: usize,
    /// Track with a cover used as illustration, if found.
    pub cover_track_id: Option<String>,
}

/// "Decade" facet (e.g. 1990 for the 1990-1999 years).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecadeFacet {
    pub decade: u32,
    pub track_count: usize,
    pub album_count: usize,
    pub cover_track_id: Option<String>,
}

/// Kinds of music sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SourceKind {
    /// Local directory (mounted folder, NTFS drive...).
    Local { path: String },
    /// Mounted removable drive (USB stick, external disk): Windows `E:\`,
    /// Linux `/media/<user>/CLE`, macOS `/Volumes/CLE`.
    Usb { path: String },
    /// Direct SMB/CIFS share to a NAS (Synology, QNAP...).
    Smb {
        host: String,
        share: String,
        user: String,
        password: String,
        base_path: String,
    },
    /// Direct HTTP(S) URL (webradio, DLNA server...).
    Http { base_url: Option<String> },
    /// UPnP/DLNA server (SSDP discovery + ContentDirectory browsing).
    Upnp { url: String },
    /// Webradio: HTTP(S) stream played directly.
    Radio { url: String },
    /// External audio input of the box (line-in, optical SPDIF, HDMI eARC, or
    /// "what you hear" loopback on Windows) read in live passthrough — #75.
    LineIn {
        /// Input device name (None = host default input).
        #[serde(default)]
        device: Option<String>,
    },
    /// Qobuz (community API + personal account) — #25.
    Qobuz {
        user: String,
        password: String,
        /// Requested quality: "mp3" (320), "flac" (16-bit) or "hires" (24-bit).
        #[serde(default = "default_qobuz_quality")]
        quality: String,
        /// Web player app_id/app_secret (optional override; otherwise
        /// auto-extracted from play.qobuz.com).
        #[serde(default)]
        app_id: Option<String>,
        #[serde(default)]
        app_secret: Option<String>,
        /// API base (optional override, e.g. test mirror).
        #[serde(default)]
        api_base: Option<String>,
    },
    /// Tidal (v1 API + OAuth redirect flow) — #25/#290.
    Tidal {
        /// Bearer token — legacy manual entry; the OAuth flow (#290) stores
        /// the session in `<data-dir>/oauth/<id>.json` instead (never in git).
        #[serde(default)]
        token: Option<String>,
        /// Legacy manual login (cookie `sid`) — unused by the OAuth flow (#290).
        #[serde(default)]
        session_id: Option<String>,
        /// Requested quality: "low" (AAC 64), "high" (AAC 320), "lossless"
        /// (16-bit / 44.1 kHz), "hires" (HI_RES_LOSSLESS: 24-bit FLAC, MQA…)
        /// or "auto" (best available, HI_RES_LOSSLESS).
        #[serde(default = "default_tidal_quality")]
        quality: String,
        /// Developer-portal app id (developer.tidal.com, free) for the OAuth
        /// redirect flow — entered per source when adding it, like Jamendo
        /// (#516). No default: without it the flow fails with error 1005.
        #[serde(default)]
        client_id: Option<String>,
        /// API base (optional override, e.g. test mirror).
        #[serde(default)]
        api_base: Option<String>,
        /// OAuth authorization server base (optional override, e.g. test mirror).
        #[serde(default)]
        auth_base: Option<String>,
        /// OAuth token endpoint (optional override, e.g. test mirror).
        #[serde(default)]
        token_url: Option<String>,
        /// Host advertised in the OAuth redirect_uri (default 127.0.0.1).
        /// Tidal only accepts redirect URIs registered on the developer
        /// portal app, so the LAN-IP redirect of #336 is rejected (1005) — #512.
        #[serde(default)]
        oauth_redirect_host: Option<String>,
        /// Fixed port of the loopback listener (default 9095); must match
        /// the registered redirect URI, so a busy port is an error — #512.
        #[serde(default)]
        oauth_port: Option<u16>,
        /// OAuth scopes requested (default r_usr w_usr); must match
        /// the scopes enabled on the developer portal app — #512.
        #[serde(default)]
        oauth_scope: Option<String>,
    },
    /// Internet Archive (archive.org) — free audio catalogue, no account needed — #84.
    Archive,
    /// Deezer — 30 s previews via the public API (no key or account) — #85.
    Deezer,
    /// Spotify public pages probe — 30 s previews via embed pages
    /// (open.spotify.com/embed/...), no account — #872. Browse a shared
    /// track/album/playlist/artist link; playback is the 30 s MP3
    /// `audioPreview`. No search, no full playback (caps: 50 playlist
    /// tracks, 10 artist top tracks).
    SpotifyProbe,
    /// Jamendo — Creative Commons music, v3.0 API with a personal `client_id`
    /// (free registration on developer.jamendo.com). Without a `client_id`,
    /// the source stays disabled with a clear message — #86.
    Jamendo {
        #[serde(default)]
        client_id: Option<String>,
    },
    /// YouTube — audio search and playback via `yt-dlp` (external binary,
    /// `AURIS_YTDLP` or PATH). No Google account for public content — #87.
    Youtube {
        /// yt-dlp format selector: "auto" = `bestaudio`, or an itag
        /// ("140" = m4a AAC 128k, "251" = opus 160k…), or a raw `-f` selector — #316.
        #[serde(default = "default_youtube_quality")]
        quality: String,
        /// Search on YouTube Music (audio tracks) instead of web search
        /// (mixes in "Music Video" results) — #316. Playback is audio-only
        /// either way (`-f bestaudio` never downloads the video itag).
        #[serde(default = "default_youtube_music_only")]
        music_only: bool,
    },
    /// Spotify Connect via librespot (child process) — #24/#737.
    ///
    /// Auris shows up as a speaker in the Spotify app: the stream is provided
    /// by Spotify to the authenticated client (no DRM circumvented). Like
    /// `LineIn`, it is an input that receives audio, not a catalogue to
    /// browse — the source card carries the librespot status and start/stop
    /// buttons instead of a file listing.
    Spotify {
        /// Speaker name shown in the Spotify app (empty = device name).
        #[serde(default)]
        device_name: String,
        /// Spotify username (legacy auth, with `password`).
        #[serde(default)]
        username: String,
        /// Spotify password — leave empty if `credentials_path` is set.
        #[serde(default)]
        password: String,
        /// Path to a librespot `credentials.json` (recommended auth, OAuth).
        #[serde(default)]
        credentials_path: String,
        /// Stream bitrate: 96, 160 or 320 kbps.
        #[serde(default = "default_spotify_bitrate")]
        bitrate: u16,
        /// Librespot backend (empty = auto: `rodio` on Windows, `alsa` otherwise).
        #[serde(default)]
        backend: String,
        /// ALSA device (backend `alsa`; "default" = system output).
        #[serde(default = "default_spotify_alsa_device")]
        alsa_device: String,
        /// Librespot cache directory (empty = `<data-dir>/spotify-cache`).
        #[serde(default)]
        cache_dir: String,
    },
}

fn default_qobuz_quality() -> String {
    "hires".to_string()
}

fn default_tidal_quality() -> String {
    "lossless".to_string()
}

fn default_youtube_quality() -> String {
    "auto".to_string()
}

fn default_youtube_music_only() -> bool {
    true
}

fn default_spotify_bitrate() -> u16 {
    320
}

fn default_spotify_alsa_device() -> String {
    "default".to_string()
}

impl SourceKind {
    /// Writable kind (import/copy to this source possible).
    pub fn is_writable(&self) -> bool {
        matches!(
            self,
            SourceKind::Local { .. } | SourceKind::Usb { .. } | SourceKind::Smb { .. }
        )
    }

    /// File-based kind that can be (re)scanned/indexed (#463): local folder,
    /// USB drive, SMB share, UPnP/DLNA server. Live input (line-in) and
    /// streaming kinds have no local files to index.
    pub fn is_scannable(&self) -> bool {
        matches!(
            self,
            SourceKind::Local { .. }
                | SourceKind::Usb { .. }
                | SourceKind::Smb { .. }
                | SourceKind::Upnp { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub kind: SourceKind,
    pub enabled: bool,
}

impl Source {
    pub fn new_local(name: &str, path: &str) -> Self {
        Source {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            kind: SourceKind::Local { path: path.into() },
            enabled: true,
        }
    }

    pub fn new_smb(
        name: &str,
        host: &str,
        share: &str,
        user: &str,
        password: &str,
        base_path: &str,
    ) -> Self {
        Source {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            kind: SourceKind::Smb {
                host: host.into(),
                share: share.into(),
                user: user.into(),
                password: password.into(),
                base_path: base_path.trim_matches('/').into(),
            },
            enabled: true,
        }
    }

    pub fn new_usb(name: &str, path: &str) -> Self {
        Source {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            kind: SourceKind::Usb { path: path.into() },
            enabled: true,
        }
    }

    pub fn new_radio(name: &str, url: &str) -> Self {
        Source {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            kind: SourceKind::Radio { url: url.into() },
            enabled: true,
        }
    }

    /// UPnP/DLNA server plugged in manually via its description URL
    /// (useful when SSDP/multicast discovery is blocked).
    pub fn new_upnp(name: &str, url: &str) -> Self {
        Source {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            kind: SourceKind::Upnp { url: url.into() },
            enabled: true,
        }
    }

    /// Returns the librespot settings if this is a Spotify Connect source
    /// (#737), `None` otherwise. The `enabled` flag comes from the source
    /// itself, not from the kind payload.
    pub fn spotify_settings(&self) -> Option<crate::SpotifySettings> {
        match &self.kind {
            SourceKind::Spotify {
                device_name,
                username,
                password,
                credentials_path,
                bitrate,
                backend,
                alsa_device,
                cache_dir,
            } => Some(crate::SpotifySettings {
                enabled: self.enabled,
                device_name: device_name.clone(),
                username: username.clone(),
                password: password.clone(),
                credentials_path: credentials_path.clone(),
                bitrate: *bitrate,
                backend: backend.clone(),
                alsa_device: alsa_device.clone(),
                cache_dir: cache_dir.clone(),
            }),
            _ => None,
        }
    }
}

/// Result of a source health probe (#117): root listing
/// then reading a short excerpt of the first audio file found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceHealth {
    pub source_id: String,
    /// `true` if the root listing responded within the timeout.
    pub ok: bool,
    /// Root-listing latency in milliseconds (`None` if it failed before measuring).
    pub latency_ms: Option<u64>,
    /// Bytes read from the playback excerpt (`None` if no audio file at the root).
    pub bytes_read: Option<u64>,
    /// Human-readable detail (error or note, e.g. "no audio file at the root").
    pub detail: String,
    /// Unix timestamp (seconds) of the probe.
    pub checked_at: i64,
}

/// Latency threshold above which a source is considered slow (#117).
pub const SOURCE_SLOW_LATENCY_MS: u64 = 2000;

/// A playlist (saved queue).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub track_ids: Vec<String>,
    pub created_at: i64,
    /// Smart playlist rules (#98): when present, `track_ids` is ignored at
    /// playback and the list is evaluated dynamically against the library.
    /// `default` for older sled playlists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<SmartRules>,
}

/// Field of a smart playlist rule (#98).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartField {
    Title,
    Artist,
    Album,
    AlbumArtist,
    Genre,
    Year,
    DurationSecs,
    TrackNumber,
    /// Format kind (`pcm`, `dsd`) as a string.
    Format,
    BitDepth,
    SampleRate,
    Source,
    HasCover,
}

/// Operator of a smart playlist rule (#98).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartOp {
    Eq,
    Ne,
    Contains,
    Gt,
    Lt,
    Gte,
    Lte,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartRule {
    pub field: SmartField,
    pub op: SmartOp,
    /// Comparison value: string (eq/ne/contains, case-insensitive),
    /// number (gt/lt/gte/lte/eq/ne), or boolean (has_cover).
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartSort {
    pub field: SmartField,
    pub desc: bool,
}

/// Rules of a JRiver-style smart playlist (#98): e.g. genre=Jazz AND year>1980.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartRules {
    /// true = all rules must match (AND), false = at least one (OR).
    #[serde(default = "smart_default_match_all")]
    pub match_all: bool,
    pub rules: Vec<SmartRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<SmartSort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

fn smart_default_match_all() -> bool {
    true
}

/// Search result group: `total` (before capping) + `items` (capped).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchGroup<T> {
    pub total: usize,
    pub items: Vec<T>,
}

/// Search results grouped by type, Nova-style (#71).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResults {
    pub tracks: SearchGroup<Track>,
    pub albums: SearchGroup<Album>,
    pub artists: SearchGroup<Artist>,
    pub playlists: SearchGroup<Playlist>,
    /// Web radios matching the query (#38) — default to stay
    /// compatible with older responses.
    #[serde(default = "empty_search_group")]
    pub radios: SearchGroup<RadioEntry>,
    /// External source results (Qobuz #25) — default to stay
    /// compatible with older responses.
    #[serde(default = "empty_search_group")]
    pub sources: SearchGroup<BrowseEntry>,
}

fn empty_search_group<T>() -> SearchGroup<T> {
    SearchGroup {
        total: 0,
        items: Vec::new(),
    }
}

/// Kind of resource shared via a public link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShareKind {
    Track,
    Album,
    Playlist,
}

/// Public share link (track, album or playlist): `/share/<token>`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareLink {
    /// Random token (32 hex characters).
    pub token: String,
    pub kind: ShareKind,
    /// Resource ID (track / album / playlist).
    pub id: String,
    /// Title frozen at share time (shown even if the resource disappears).
    pub title: String,
    pub created_at: i64,
    /// Expiration (unix timestamp); `None` = permanent.
    pub expires_at: Option<i64>,
}

impl ShareLink {
    pub fn is_expired(&self, now: i64) -> bool {
        self.expires_at.is_some_and(|e| now >= e)
    }
}

/// Kind of resource marked as favorite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FavKind {
    Track,
    Album,
    Artist,
}

/// Local library favorites (persisted server-side).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Favorites {
    #[serde(default)]
    pub tracks: Vec<String>,
    #[serde(default)]
    pub albums: Vec<String>,
    #[serde(default)]
    pub artists: Vec<String>,
}

/// Global library stats (Volumio `/api/v1/collectionstats` equivalent, #74).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryStats {
    pub artists: usize,
    pub albums: usize,
    pub tracks: usize,
    pub playtime_secs: f64,
}

/// A play recorded in the history (#69): track + Unix timestamp.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub track_id: String,
    pub played_at: i64,
}

/// A recorded skip (#120 — Flow): track + Unix timestamp.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkipEntry {
    pub track_id: String,
    pub skipped_at: i64,
}

/// Pinnable category (#70 — "Pin anything" Nova-style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PinKind {
    Album,
    Playlist,
    Radio,
}

/// Resources pinned at the top of the home screen / views (#70), persisted server-side.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Pins {
    #[serde(default)]
    pub albums: Vec<String>,
    #[serde(default)]
    pub playlists: Vec<String>,
    #[serde(default)]
    pub radios: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayStatus {
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    Off,
    All,
    One,
}

/// Active audio output: local DAC or browser ("Play here").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum OutputMode {
    #[default]
    Local,
    /// "Play here": decoded PCM is streamed to the browser via /ws/audio.
    Browser,
    /// Chromecast (CastV2) — #28: the local DAC is muted and the post-gain PCM
    /// is served to the Cast device over HTTP (/cast/stream, LOADed in LIVE
    /// mode). Same engine path as Browser, different label + persistence.
    Cast,
}

impl OutputMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            OutputMode::Local => "local",
            OutputMode::Browser => "browser",
            OutputMode::Cast => "cast",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "local" => Some(OutputMode::Local),
            "browser" => Some(OutputMode::Browser),
            "cast" => Some(OutputMode::Cast),
            _ => None,
        }
    }
}

/// Frame sent to clients of the browser stream (`/ws/audio`).
#[derive(Debug, Clone)]
pub enum BrowserFrame {
    /// Specifies the stream format (sent on every track change).
    Spec { rate: u32, channels: u16 },
    /// Interleaved f32 samples, post-gain (the UI volume is applied server-side).
    Pcm(std::sync::Arc<[f32]>),
}

/// Full player state, sent as-is to the UI (REST + WebSocket).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerState {
    pub status: PlayStatus,
    pub current: Option<Track>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub volume: u8,
    pub muted: bool,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub queue: Vec<Track>,
    pub queue_index: Option<usize>,
    pub audio_device: Option<String>,
    pub current_format: Option<AudioFormat>,
    /// Maximum allowed volume (playback.max_volume setting).
    #[serde(default = "default_max_volume")]
    pub max_volume: u8,
    /// Volume mode: "software" or "disabled" (bit-perfect).
    #[serde(default = "default_volume_mode")]
    pub volume_mode: String,
    /// Active output: "local" (DAC) or "browser" ("Play here").
    #[serde(default)]
    pub output_mode: OutputMode,
    /// Audio backend actually used: "cpal" (shared), "exclusive"
    /// (exclusive WASAPI, bit-perfect) or "browser".
    #[serde(default = "default_output_backend")]
    pub output_backend: String,
    /// Live stream (webradio): unknown duration, endless playback, seek ignored.
    #[serde(default)]
    pub is_live: bool,
    /// Current track on a live stream (ICY `StreamTitle` metadata).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_title: Option<String>,
    /// Artist and title parsed from `stream_title` (#672); absent when the
    /// station sends no `Artist - Title` pair.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_track: Option<StreamTrack>,
    /// Copy actually played when the current track is a `spotify:` URI
    /// (#833), read from the match memory; absent for every other track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<ResolvedSource>,
}

/// How the played copy of a Spotify track was found (#833).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResolvedOrigin {
    /// Found by the automatic search on the sources, remembered for the
    /// life of the process (spotify_cache).
    Search,
    /// Picked by the user among the candidates, kept on this machine (#832).
    Chosen,
}

/// Copy actually played for a `spotify:` track (#833): where the stream
/// comes from. Plain reads of the match memory, never a network search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedSource {
    /// URI of the copy actually played, e.g. `src://yt/video/<id>`.
    pub uri: String,
    pub source_id: String,
    pub source_name: String,
    pub origin: ResolvedOrigin,
}

/// Origin of a radio listed by the API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RadioOrigin {
    /// Radio shipped with Auris.
    Builtin,
    /// Favorite added by the user (persisted in `<data-dir>/radios.json`).
    Favorite,
    /// `kind = "radio"` source from the configuration.
    Source,
}

/// A web radio (webradio): name + HTTP(S) stream URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadioEntry {
    pub id: String,
    pub name: String,
    pub url: String,
    pub origin: RadioOrigin,
}

fn default_output_backend() -> String {
    "cpal".into()
}

fn default_max_volume() -> u8 {
    100
}

fn default_volume_mode() -> String {
    "software".into()
}

impl Default for PlayerState {
    fn default() -> Self {
        PlayerState {
            status: PlayStatus::Stopped,
            current: None,
            position_secs: 0.0,
            duration_secs: 0.0,
            volume: 80,
            muted: false,
            repeat: RepeatMode::Off,
            shuffle: false,
            queue: Vec::new(),
            queue_index: None,
            audio_device: None,
            current_format: None,
            max_volume: 100,
            volume_mode: "software".into(),
            output_mode: OutputMode::Local,
            output_backend: default_output_backend(),
            is_live: false,
            stream_title: None,
            stream_track: None,
            resolved: None,
        }
    }
}

impl PlayerState {
    /// Sets the ICY title of a live stream and the track parsed from it (#672).
    pub fn set_stream_title(&mut self, title: Option<String>) {
        self.stream_track = title.as_deref().and_then(parse_icy_title);
        self.stream_title = title;
    }
}

/// Real-time events pushed over the WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WsEvent {
    #[serde(rename = "type")]
    pub kind: String,
    pub payload: serde_json::Value,
}

impl WsEvent {
    pub fn state(state: &PlayerState) -> Self {
        WsEvent {
            kind: "state".into(),
            payload: serde_json::to_value(state).unwrap_or_default(),
        }
    }
    pub fn queue(queue: &[Track]) -> Self {
        WsEvent {
            kind: "queue".into(),
            payload: serde_json::to_value(queue).unwrap_or_default(),
        }
    }
    pub fn message(kind: &str, msg: &str) -> Self {
        WsEvent {
            kind: kind.into(),
            payload: serde_json::json!({ "message": msg }),
        }
    }
}

/// Info about an available update.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub checked_at: i64,
    /// Active update channel: "stable" (v* tags) or "nightly" (#201).
    #[serde(default = "default_channel")]
    pub channel: String,
    /// Error message of the last check, when it failed (#309): the UI shows
    /// it instead of rendering an empty version as "vundefined".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Release notes (changelog) of the latest release, when published (#380):
    /// shown in the update modal so the user sees what the update brings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Publication date of the latest release, ISO 8601 as returned by the
    /// GitHub API (#496): shown in the « Journal des modifications » header of
    /// the update notice, Readest-style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
}

fn default_channel() -> String {
    "stable".to_string()
}

impl UpdateInfo {
    /// Well-formed info for a failed check (#309): empty latest version,
    /// `update_available` false, `error` set — always safe to serialize.
    pub fn errored(
        current_version: impl Into<String>,
        channel: impl Into<String>,
        error: impl Into<String>,
    ) -> Self {
        UpdateInfo {
            current_version: current_version.into(),
            latest_version: String::new(),
            update_available: false,
            release_url: None,
            checked_at: chrono::Utc::now().timestamp(),
            channel: channel.into(),
            error: Some(error.into()),
            notes: None,
            published_at: None,
        }
    }
}

/// Description of an audio output device (DAC).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
    pub sample_rates: Vec<u32>,
    pub supports_i24: bool,
    pub supports_f32: bool,
    pub max_channels: u16,
    /// Bluetooth output (A2DP sink) — #34. Old persisted JSON without the
    /// field deserializes to `false`.
    #[serde(default)]
    pub is_bluetooth: bool,
}

/// Heuristic detection of a Bluetooth audio output from its device name — #34.
/// Deterministic on Linux (PulseAudio/PipeWire expose `bluez_output.<MAC>`
/// sinks); on Windows, WASAPI endpoint names carry the model suffix (`8BT`),
/// `Bluetooth`, `Hands-Free AG Audio`, …
pub fn looks_like_bluetooth(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if n.contains("bluez_output")
        || n.contains("bluetooth")
        || n.contains("ag audio")
        || n.contains("hands-free")
    {
        return true;
    }
    // Model suffix like "8BT": a token ending in "bt" preceded by a digit.
    n.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| match tok.strip_suffix("bt") {
            Some(rest) => {
                !rest.is_empty() && rest.chars().last().is_some_and(|c| c.is_ascii_digit())
            }
            None => false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_like_bluetooth_34() {
        // Linux/PulseAudio-PipeWire : nom deterministe
        assert!(looks_like_bluetooth(
            "bluez_output.58_4C_9A_01_02_03.a2dp_sink"
        ));
        // Windows WASAPI : suffixe de modele, marqueurs BT
        assert!(looks_like_bluetooth("Eris Sub 8BT"));
        assert!(looks_like_bluetooth("Eris Sub 8BT Stereo"));
        assert!(looks_like_bluetooth("WH-1000XM4 Hands-Free AG Audio"));
        assert!(looks_like_bluetooth("MacBook Pro Speakers (Bluetooth)"));
        // DAC classique : non
        assert!(!looks_like_bluetooth("USB DAC"));
        assert!(!looks_like_bluetooth("Subwoofer"));
        assert!(!looks_like_bluetooth("HDMI Output"));
        assert!(!looks_like_bluetooth("debt collector"));
    }

    #[test]
    fn audio_device_info_is_bluetooth_serde_34() {
        // JSON historique (sans le champ) -> false, pas d'erreur
        let old = r#"{"name":"USB DAC","is_default":true,"sample_rates":[44100],"supports_i24":false,"supports_f32":true,"max_channels":2}"#;
        let d: AudioDeviceInfo = serde_json::from_str(old).unwrap();
        assert!(!d.is_bluetooth);
        // aller-retour conserve le flag
        let mut d2 = d.clone();
        d2.is_bluetooth = true;
        let j = serde_json::to_string(&d2).unwrap();
        assert!(j.contains("\"is_bluetooth\":true"));
        let back: AudioDeviceInfo = serde_json::from_str(&j).unwrap();
        assert!(back.is_bluetooth);
    }

    fn kind_of(extra: serde_json::Value) -> SourceKind {
        let mut v = serde_json::json!({"id": "x", "name": "n", "enabled": true});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value::<Source>(v).unwrap().kind
    }

    #[test]
    fn source_kind_is_scannable_463() {
        // file-based kinds: scannable (#463)
        assert!(kind_of(serde_json::json!({"kind": "local", "path": "/music"})).is_scannable());
        assert!(kind_of(serde_json::json!({"kind": "usb", "path": "/media/usb"})).is_scannable());
        assert!(kind_of(serde_json::json!({"kind": "smb", "host": "nas", "share": "music", "user": "u", "password": "p", "base_path": ""})).is_scannable());
        assert!(
            kind_of(serde_json::json!({"kind": "upnp", "url": "http://nas:8200/"})).is_scannable()
        );
        // live input and streaming kinds: nothing to index
        assert!(!kind_of(serde_json::json!({"kind": "linein", "device": null})).is_scannable());
        assert!(!kind_of(serde_json::json!({"kind": "radio", "url": "http://x"})).is_scannable());
        assert!(!kind_of(serde_json::json!({"kind": "http", "base_url": null})).is_scannable());
        assert!(
            !kind_of(serde_json::json!({"kind": "qobuz", "user": "u", "password": "p"}))
                .is_scannable()
        );
        assert!(!kind_of(serde_json::json!({"kind": "tidal"})).is_scannable());
        assert!(!kind_of(serde_json::json!({"kind": "archive"})).is_scannable());
        assert!(!kind_of(serde_json::json!({"kind": "deezer"})).is_scannable());
        assert!(!kind_of(serde_json::json!({"kind": "spotifyprobe"})).is_scannable());
        assert!(!kind_of(serde_json::json!({"kind": "jamendo"})).is_scannable());
        assert!(!kind_of(serde_json::json!({"kind": "youtube"})).is_scannable());
    }

    #[test]
    fn update_info_published_at_serde_496() {
        // #496: absent -> skipped in JSON (old payloads stay valid), present -> round-trips
        let i = UpdateInfo::errored("0.9.0", "stable", "boom");
        let v = serde_json::to_value(&i).unwrap();
        assert!(v.get("published_at").is_none());
        let mut i2 = i.clone();
        i2.published_at = Some("2026-12-12T10:00:00Z".to_string());
        let v2 = serde_json::to_value(&i2).unwrap();
        assert_eq!(v2["published_at"], "2026-12-12T10:00:00Z");
        let back: UpdateInfo = serde_json::from_value(v2).unwrap();
        assert_eq!(back.published_at.as_deref(), Some("2026-12-12T10:00:00Z"));
        // legacy payload without the field still deserializes
        let legacy = serde_json::json!({
            "current_version": "0.9.0",
            "latest_version": "0.9.1",
            "update_available": true,
            "release_url": null,
            "checked_at": 1
        });
        let old: UpdateInfo = serde_json::from_value(legacy).unwrap();
        assert_eq!(old.published_at, None);
    }

    #[test]
    fn output_mode_cast_roundtrip_28() {
        // #28: the Cast variant must round-trip like Local/Browser
        assert_eq!(OutputMode::Local.as_str(), "local");
        assert_eq!(OutputMode::Browser.as_str(), "browser");
        assert_eq!(OutputMode::Cast.as_str(), "cast");
        assert_eq!(OutputMode::parse("local"), Some(OutputMode::Local));
        assert_eq!(OutputMode::parse("browser"), Some(OutputMode::Browser));
        assert_eq!(OutputMode::parse("cast"), Some(OutputMode::Cast));
        assert_eq!(OutputMode::parse("nope"), None);
        // serde uses the same lowercase labels
        assert_eq!(
            serde_json::to_string(&OutputMode::Cast).unwrap(),
            "\"cast\""
        );
        assert_eq!(
            serde_json::from_str::<OutputMode>("\"cast\"").unwrap(),
            OutputMode::Cast
        );
    }
}
