// Serveur mock pour les tests e2e Playwright : sert ui/dist en statique, une API
// /api/* minimale en mémoire, et un WebSocket /ws qui pousse l'état du lecteur.
// Lancé automatiquement par playwright.config.ts (webServer).

import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";
import { WebSocketServer } from "ws";
import { ARCHIVE_FILTER_MOCK, bigLibrary, BROWSE_MOCK, resetBrowseMock, SEARCH_ALBUMS_MOCK, SEARCH_ARTISTS_MOCK, SEARCH_PLAYLISTS_MOCK, SEARCH_RADIOS_MOCK, SEARCH_SOURCES_MOCK, SEARCH_TRACKS_MOCK } from "./mock-data.mjs";
import { REMOTE_DEFAULT, REMOTE_STATES, TAILSCALE_LOGIN_URL, remoteAccessBody, tailscaleStatusBody } from "./mock-remote-access.mjs";
import { NETWORK_DEFAULT, musicAppsBody } from "./mock-music-apps.mjs";

const DIST = fileURLToPath(new URL("../dist", import.meta.url));
const PORT = Number(process.env.PORT || 4173);

const TITLES = ["Un", "Deux", "Trois"];
const tracks = TITLES.map((n, i) => ({
  id: `t${i + 1}`,
  title: `Morceau ${n}`,
  artist: "Artiste Test",
  album: "Album Test",
  album_artist: "Artiste Test",
  duration_secs: 200 + i + 1,
  track_number: i + 1,
  disc_number: 1,
  year: 2026,
  genre: null,
  uri: `auris://local/t${i + 1}`,
  source_id: "local",
  format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 },
  size_bytes: null,
  has_cover: false,
}));

const albums = ["Alpha", "Beta", "Gamma"].map((name, i) => ({
  id: `al${i + 1}`,
  title: `Album ${name}`,
  artist: "Artiste Test",
  year: 2020 + i,
  cover_track_id: `t${i + 1}`,
  track_count: 10 + i,
  duration_secs: 2400 + i * 100,
  album_artist: "Artiste Test",
  genre: null,
  added_at: 1,
}));

const radioTrack = {
  id: "radio-live",
  title: "Radio Test",
  artist: "Radio Test",
  album: "",
  album_artist: "Radio Test",
  duration_secs: null,
  track_number: null,
  disc_number: null,
  year: null,
  genre: null,
  uri: "http://stream.radio.test/live",
  source_id: "radio",
  format: null,
  size_bytes: null,
  has_cover: false,
};

function initialState() {
  return {
    status: "playing",
    current: tracks[0],
    position_secs: 12,
    duration_secs: tracks[0].duration_secs,
    volume: 80,
    muted: false,
    repeat: "off",
    shuffle: false,
    queue: [...tracks],
    queue_index: 0,
    audio_device: "default",
    current_format: tracks[0].format,
    max_volume: 100,
    volume_mode: "percent",
    output_mode: "local",
    output_backend: "mock",
    is_live: false,
    stream_title: null,
    stream_track: null,
    resolved: null,
  };
}

let state = initialState();
let mockSources = [];
let mockLibrary = null; // #1059: { artists, albums }, set by POST /api/__test/mock-library

// #371 : données par défaut pour les routes ajoutées au mock (filet de sécurité
// check-mock-routes.mjs : 100 % des routes /api/* du backend ont un handler).
const DIR_STATION_MOCK = { id: "radio-live", name: "Radio Test", url: "http://stream.radio.test/live", favicon: "", bitrate: 128, codec: "mp3", tags: "test", country: "FR", votes: 10 };
const RIP_IDLE = { whipper_available: false, whipper_version: "", phase: "idle", device: null, progress: 0, current_track: 0, total_tracks: 0, toc: [], output_dir: null, log: [], error: null };
const BT_IDLE = { available: false, version: "", management: "none", os: "linux", adapter_on: false, adapter_state: "unknown", scanning: false, devices: [], found: [], bt_outputs: [], log: [], error: null };
let remoteState = REMOTE_DEFAULT; // #850 : surchargeable via POST /api/__test/remote-access
let mpdError = null; // #1087: POST /api/__test/music-apps
let btState = BT_IDLE; // #34 : surchargeable via POST /api/__test/mock-bluetooth
const CAST_IDLE = { available: true, scanning: false, devices: [], active: null, log: [], error: null };
let castState = CAST_IDLE;
// #668: other devices with Auris open, and the "Play here" target
const MOCK_DEVICES = [{ id: "mock-ipad", name: "Safari · iPad" }, { id: "mock-phone", name: "Chrome · Android" }];
let mockTarget = null; // #28 : surchargeable via POST /api/__test/mock-cast
const SPOT_IDLE = { available: false, version: "", running: false, pid: null, device_name: "Auris Mock", backend: "", bitrate: 0, last_event: null, track_id: null, position_ms: null, codec: "", tags: "", country: "", votes: 0 };
// PNG 1x1 transparent : les pistes du mock n'ont pas de pochette, on sert un placeholder
const PNG_1PX = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
let mockShares = [];
let mrState = { self_id: "mock-self", self_name: "Auris Mock", peers: [], groups: [], clocks: [] };
let lastSourceWrite = null; // #316 : dernier POST/PUT /api/sources (vu via __test/last-source)
let mockHealth = [];
const spotifyMatches = new Map(); // #832: spotify:track:<id> -> chosen copy (PUT/DELETE /api/spotify/match)
// #319 : scan simulé avec progression (POST /api/library/scan, GET .../status)
function scanIdle() { return { running: false, source_id: null, source_name: null, scanned: 0, added: 0, errors: 0, last_error: null, finished_at: null, total: 0, phase: "idle", current: null }; }
let mockScan = scanIdle();
let mockScanPolls = 0;
// Sessions OAuth simulées (#290) : une source passe « connectée » après /oauth/start.
let mockOauth = new Set();
let mockOauthExpired = new Set(); // #290 : sessions expirées (bouton « Reconnecter »)
// Épingles (#70/#174) + playlists de démo pour /api/pins/resolved.
let mockPins = { albums: [], playlists: [], radios: [] };
let mockPlaylists = [];
function resolvedPins() {
  return {
    albums: mockPins.albums
      .map((id) => albums.find((a) => a.id === id))
      .filter(Boolean)
      .map((a) => ({ ...a, cover_url: a.cover_track_id ? `/api/library/cover/${a.cover_track_id}` : null })),
    playlists: mockPins.playlists.map((id) => mockPlaylists.find((p) => p.id === id)).filter(Boolean),
    radios: mockPins.radios,
  };
}
let rec = { recording: false, url: null, started_at: null, elapsed_secs: 0, current_title: null, bytes_written: 0, files: [], output_dir: null, error: null };
// #184 : enregistrements radio fictifs sous src://mock-local/Enregistrements radio/
const REC_DIR = "src://mock-local/Enregistrements radio/";
const recFilesInit = () => [
  { name: "Artiste - Titre 1.mp3", uri: `${REC_DIR}Radio Test/Artiste - Titre 1.mp3`, is_dir: false, size: 3200000, format: { kind: "mp3", sample_rate: 44100, channels: 2 }, is_audio: true },
  { name: "Artiste - Titre 2.mp3", uri: `${REC_DIR}Radio Test/Artiste - Titre 2.mp3`, is_dir: false, size: 2800000, format: { kind: "mp3", sample_rate: 44100, channels: 2 }, is_audio: true },
];
let recFiles = recFilesInit();
// Flow (#120) : état du mix infini + skips enregistrés sur « next » manuel.
let flow = { active: false, started_at: null, generated_at: null, count: 0, seed: null };
let skips = {};
// #200 : statut yt-dlp mock, basculé à « installé » par POST /api/ytdlp/install
const ytdlpInit = () => ({ installed: false, version: null, path: "yt-dlp", source: "path", managed_path: "/data/auris/bin/yt-dlp" });
let ytdlp = ytdlpInit();
// #874 : binaire Tailscale géré par Auris, basculé à « installé » par POST /api/remote-access/tailscale/install
let tsInstalled = false;
let mockChannel = "stable"; // #309
let mockUpdate = null; // #309 : payload GET /api/system/update forcé par un test
const MOCK_GIT = "v0.8.0-12-g970d363";
let mockGit = MOCK_GIT; // #1131: POST /api/__test/build
let cutUntil = 0; // #1131: POST /api/__test/cut
function flowStatus() {
  const entries = Object.entries(skips).sort((a, b) => b[1] - a[1]);
  return {
    active: flow.active,
    started_at: flow.started_at ?? undefined,
    generated_at: flow.generated_at ?? undefined,
    count: flow.count || undefined,
    seed: flow.seed,
    total_skips: entries.reduce((n, [, c]) => n + c, 0),
    top_skips: entries.slice(0, 5).map(([track_id, count]) => {
      const t = state.queue.find((x) => x.id === track_id) || tracks.find((x) => x.id === track_id);
      return { track_id, count, title: t?.title ?? track_id, artist: t?.artist ?? "" };
    }),
  };
}
function genFlow(n) {
  return Array.from({ length: n }, (_, i) => ({
    ...tracks[i % tracks.length],
    id: `flow-${i + 1}`,
    title: `Flow ${i + 1} — ${tracks[i % tracks.length].title}`,
    uri: `auris://local/flow-${i + 1}`,
  }));
}

let downloadsJobs = [];

function goLive(overrides = {}) {
  Object.assign(state, {
    status: "playing",
    current: radioTrack,
    position_secs: 0,
    duration_secs: 0,
    queue: [radioTrack],
    queue_index: 0,
    current_format: null,
    is_live: true,
    stream_title: "Artiste Live — Morceau Live",
    stream_track: { artist: "Artiste Live", title: "Morceau Live" },
    ...overrides,
  });
  broadcast();
  return state;
}

const SECRET_MASK = "********";

function maskStr(v) {
  return typeof v === "string" && v.trim() !== "" ? SECRET_MASK : v ?? "";
}

function maskOptStr(v) {
  return typeof v === "string" && v.trim() !== "" ? SECRET_MASK : null;
}

function maskSettingsOut(s) {
  return {
    ...s,
    system: { ...s.system, access_token: maskOptStr(s.system?.access_token) },
    lastfm: {
      ...s.lastfm,
      api_key: maskStr(s.lastfm?.api_key),
      shared_secret: maskStr(s.lastfm?.shared_secret),
      session_key: maskStr(s.lastfm?.session_key),
    },
    listenbrainz: { ...s.listenbrainz, user_token: maskStr(s.listenbrainz?.user_token) },
    spotify: { ...s.spotify, password: maskStr(s.spotify?.password) },
  };
}

function keepStr(next, prev) {
  return typeof next === "string" && next.trim() === SECRET_MASK ? (prev ?? "") : (next ?? "");
}

function keepOptStr(next, prev) {
  if (typeof next !== "string") return null;
  const t = next.trim();
  if (t === SECRET_MASK) return prev ?? null;
  return t === "" ? null : t;
}

const DEFAULT_APPEARANCE = Object.freeze({ theme: "dark", accent: "#D4AF37", language: "fr", background: null, theme_settings: {}, text_scale: "default" });

const settings = {
  playback: {
    volume_curve: "logarithmic", max_volume: 100, volume_mode: "software",
    gapless: true, stream_cache_enabled: true, crossfade_secs: 0, resampling: false, dsd_mode: "dop",
    sleep_timer: null, wake_time: null,
    eq: { enabled: false, bands: [31, 63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000].map((f) => ({ freq_hz: f, gain_db: 0 })) },
    loudness: false, loudness_target_lufs: -14, skip_ai: false, on_unresolvable: "stop", karaoke: false, karaoke_intensity: 70,
    automix: false, automix_max_secs: 8,
  },
  appearance: structuredClone(DEFAULT_APPEARANCE),
  system: { device_name: "Auris Mock", behind_tls_proxy: false },
  network: { ...NETWORK_DEFAULT },
  sources: { metadata_discovery: true, health_check: false, stream_order: ["qobuz", "tidal", "archive", "youtube"] },
  lastfm: {},
  listenbrainz: {},
  discord: {},
  musicbrainz: {},
  spotify: {},
  bluetooth: { enabled: false, auto_connect: true, preferred: "" },
  cast: { enabled: true },
  camilla: {},
  plugins: { registry_url: "https://raw.githubusercontent.com/mjcc30/auris-plugins/main/index.json" },
  themes: { registry_url: "https://raw.githubusercontent.com/mjcc30/auris-themes/main/index.json" },
  modules: { flow: true, automix: true, sing: true, cover_flow: true, ai_badge: true, rich_presence: true, offline: true },
  // #439 : quick actions épinglées sur l'Accueil (persistance settings)
  home: { quick_actions: [] },
};

function setCurrent(index) {
  const i = Math.max(0, Math.min(index, state.queue.length - 1));
  state.queue_index = state.queue.length ? i : null;
  state.current = state.queue[i] ?? null;
  state.position_secs = 0;
  state.duration_secs = state.current?.duration_secs ?? 0;
  state.current_format = state.current?.format ?? null;
  state.status = state.current ? "playing" : "stopped";
  // #833 : copie résolue d'un titre Spotify — « chosen » si le test a mémorisé
  // un choix via PUT /api/spotify/match, sinon « search ».
  // #870 : l'URI jouée est celle du choix mémorisé (comme le vrai backend),
  // sinon la copie archive.org par défaut du mock ; la source est résolue
  // dans la liste des sources du test pour porter le bon nom.
  const chosenCopy = spotifyMatches.get(state.current?.uri ?? "");
  const copyUri = chosenCopy ?? "src://mock-archive/file/KindOfBlue/01 - So What.mp3";
  const copySourceId = /^src:\/\/([^/]+)/.exec(copyUri)?.[1] ?? "mock-archive";
  state.resolved = state.current?.uri.startsWith("spotify:")
    ? {
        uri: copyUri,
        source_id: copySourceId,
        source_name: mockSources.find((s) => s.id === copySourceId)?.name ?? copySourceId,
        origin: chosenCopy ? "chosen" : "search",
      }
    : null;
  broadcast();
  return state;
}

// #154 : catalogue communautaire de plugins (registre index.json mock) +
// liste des plugins « installés » (état du mock).
const CATALOG_MOCK = {
  registry_url: "https://raw.githubusercontent.com/mjcc30/auris-plugins/main/index.json",
  cached: false,
  fetched_at: 1_700_000_000,
  version: 1,
  updated_at: "2026-12-08T00:00:00Z",
  plugins: [
    { id: "qobuz", name: "Qobuz", version: "0.2.1", category: "source", authors: ["Jean Dupont"], license: "AGPL-3.0-only", homepage: "https://github.com/jean/auris-qobuz", description: "Source Qobuz (abonnement requis)", min_auris: "0.4.0", asset_url: "https://plugins.example.com/qobuz.zip", sha256: "a".repeat(64), bin: "auris-plugin-qobuz", manifest_url: null },
    { id: "lyrics", name: "Paroles sync", version: "1.1.0", category: "metadata", authors: ["Alice"], license: "MIT", homepage: null, description: "Paroles synchronisées (lrclib)", min_auris: null, asset_url: "https://plugins.example.com/lyrics.zip", sha256: "b".repeat(64), bin: "auris-plugin-lyrics", manifest_url: null },
    { id: "chromecast", name: "Chromecast", version: "0.9.0", category: "output", authors: ["Bob"], license: "AGPL-3.0-only", homepage: null, description: "Sortie audio Chromecast", min_auris: null, asset_url: "https://plugins.example.com/chromecast.zip", sha256: "c".repeat(64), bin: "auris-plugin-chromecast", manifest_url: null },
  ],
};

let installedPlugins = [];

// #155 : catalogue communautaire de thèmes (registre index.json mock) +
// thèmes « installés » depuis le catalogue (état du mock).
const THEMES_MOCK = {
  version: 1,
  updated_at: "2026-12-08T00:00:00Z",
  themes: [
    { id: "classipod-dark", name: "Classipod Dark", version: "1.2.0", authors: ["Jean Dupont"], license: "MIT", homepage: null, description: "Thème Classipod sombre avec accent rose", preview_url: "https://themes.example.com/classipod-dark.png", asset_url: "https://themes.example.com/classipod-dark.zip", sha256: "d".repeat(64) },
    { id: "aurora-2", name: "Aurora 2", version: "0.3.0", authors: ["Alice"], license: "CC-BY-4.0", homepage: null, description: "Dégradé aurora boréal", preview_url: null, asset_url: "https://themes.example.com/aurora-2.zip", sha256: "e".repeat(64) },
  ],
};
let installedThemes = [];

const GET_ROUTES = {
  "/api/auth/status": { required: false, authenticated: true },
  // #850: read-only Tailscale state, switchable with POST /api/__test/remote-access
  "/api/remote-access": () => remoteAccessBody(remoteState, settings),
  "/api/music-apps": () => musicAppsBody(settings.network, mpdError),
  // #874: Auris-managed Tailscale binary
  "/api/remote-access/tailscale/status": () => tailscaleStatusBody(tsInstalled),
  "/api/state": () => state,
  // #794: a DSD track on a Linux DAC; dsd_mode follows the saved setting, native uses the ALSA "dsd-natif" backend
  "/api/signal-path": () => ({
    service: "local", uri: "local://music/dsd.dsf", title: "Piste DSD", live: false, stream_title: null,
    format_kind: "dsd", sample_rate: 5644800, bits: 1, channels: 2, resampling: false,
    dsd_mode: settings.playback.dsd_mode, exclusive: false,
    output_backend: settings.playback.dsd_mode === "native" ? "dsd-natif" : "cpal", output_mode: "local", device: "DAC USB",
    volume_mode: "disabled", volume_curve: "logarithmic", volume: 100, max_volume: 100, muted: false,
    loudness: false, loudness_target_lufs: -14, loudness_gain_db: null, eq_enabled: false, eq_bands: [],
    dsp: "Interne", crossfade_secs: 0, gapless: true,
  }),
  "/api/sources": () => mockSources,
  "/api/sources/health": () => mockHealth,
  "/api/flow": () => flowStatus(),
  "/api/audio/devices": [],
  "/api/system/info": () => ({
    name: "auris-mock", version: "0.9.0", git: mockGit, build_time: "2026-11-30 21:00 UTC", os: "linux", arch: "x86_64",
    uptime_secs: 42, track_count: tracks.length, source_count: 0, audio_device: "default",
  }),
  "/api/system/update": () => mockUpdate ?? { current_version: "0.9.0", latest_version: "0.9.0", update_available: false, release_url: "https://github.com/mjcc30/auris/releases/latest", checked_at: 0, channel: mockChannel },
  "/api/ytdlp/status": () => ytdlp,
  "/api/settings": () => maskSettingsOut(settings),
  "/api/stream-cache": () => ({
    enabled: settings.playback.stream_cache_enabled,
    bytes: 0,
    files: 0,
    quota_bytes: 2 * 1024 * 1024 * 1024,
  }),
  "/api/packs": () => ({
    themes: [
      { id: "dark", name: "Sombre", builtin: true, preview: false, has_settings: false },
      { id: "light", name: "Clair", builtin: true, preview: false, has_settings: false },
      { id: "system", name: "Système", builtin: true, preview: false, has_settings: false },
      { id: "aurora", name: "aurora", builtin: true, preview: false, has_settings: false },
      { id: "classipod", name: "Classipod", builtin: true, preview: false, has_settings: false },
      { id: "timon", name: "timon", builtin: true, preview: false, has_settings: false },
      { id: "timon-light", name: "timon-light", builtin: true, preview: false, has_settings: false },
      ...installedThemes,
    ],
    locales: [
      { id: "fr", name: "Français", builtin: true, preview: false, has_settings: false },
      { id: "en", name: "English", builtin: true, preview: false, has_settings: false },
    ],
  }),
  "/api/themes/catalog": () => ({ registry_url: settings.themes.registry_url, cached: false, fetched_at: 1700000000, ...THEMES_MOCK }),
  "/api/favorites": { tracks: [], albums: [], artists: [] },
  "/api/library/stats": { tracks: tracks.length, albums: 1, artists: 1, playtime_secs: 600 },
  "/api/pins": () => mockPins,
  "/api/pins/resolved": () => resolvedPins(),
  "/api/upnp/discover": [],
  "/api/library/albums": () => mockLibrary?.albums ?? albums,
  "/api/library/artists": () => mockLibrary?.artists ?? [],
  "/api/library/tracks": tracks,
  "/api/library/history": [],
  "/api/playlists": () => mockPlaylists,
  "/api/radios": [],
  "/api/alarms": () => ({
    sleep_timer: settings.playback?.sleep_timer ?? null,
    sleep_remaining_secs: settings.playback?.sleep_timer ? settings.playback.sleep_timer * 60 : null,
    wake_time: settings.playback?.wake_time ?? null,
  }),
  "/api/radios": {
    favorites: [],
    builtin: [{ id: "radio-live", name: "Radio Test", url: radioTrack.uri, origin: "builtin" }],
    sources: [],
  },
  "/api/radio/record/status": () => rec,
  "/api/downloads": () => ({ jobs: downloadsJobs }),
  "/api/plugins": () => installedPlugins,
  "/api/plugins/catalog": () => CATALOG_MOCK,
  // #371 : routes GET statiques manquantes
  "/api/queue": () => state.queue,
  "/api/favorites/resolved": { tracks: [], albums: [], artists: [] },
  "/api/radios/dir/genres": [{ name: "Rock", count: 2 }, { name: "Jazz", count: 3 }],
  "/api/radios/dir/countries": [{ name: "France", code: "FR", count: 5 }],
  "/api/radios/dir/stations": [DIR_STATION_MOCK],
  "/api/radios/selection": [{ name: "Sélection du moment", stations: [DIR_STATION_MOCK] }],
  "/api/radios/artist": { artist: "Artiste Test", tag: "rock", stations: [DIR_STATION_MOCK] },
  "/api/podcasts": [],
  "/api/podcasts/subscriptions": [],
  "/api/podcasts/feed": { title: "", author: "", artwork: "", description: "", feed_url: "", episodes: [] },
  "/api/ripcd/status": () => RIP_IDLE,
  "/api/spotify/status": () => SPOT_IDLE,
  "/api/bluetooth/status": () => btState,
  "/api/cast/devices": () => castState,
  "/api/player/clients": () => ({ clients: MOCK_DEVICES, target: mockTarget }),
  "/api/usb/devices": [],
  "/api/shares": () => mockShares,
  "/api/network/interfaces": [],
  "/api/multiroom/state": () => mrState,
  "/api/multiroom/clock": () => mrState.clocks ?? [],
  "/api/audio/input-devices": [],
  "/api/audio/dop-status": { windows: false, current_device: null, devices: [], exclusive_supported: false, exclusive_enabled: false },
  "/api/system/storage": { data_dir: "/data/auris", used_bytes: 0, total_bytes: 0, free_bytes: 0 },
  "/api/settings/backup": { ok: true, note: "mock : pas de sauvegarde réelle" },
};

async function handleApi(req, res, url) {
  const path = url.pathname;
  const send = (code, body) => {
    res.writeHead(code, { "content-type": "application/json" });
    res.end(JSON.stringify(body));
  };
  if (path === "/api/state" && req.headers["x-queue-rev"]) return send(200, lightState(Number(req.headers["x-queue-rev"])));
  if (req.method === "GET" && GET_ROUTES[path] !== undefined) {
    const v = GET_ROUTES[path];
    return send(200, typeof v === "function" ? v() : v);
  }
  // #510 : pochette distante des entrées Qobuz (cover_url) — PNG 1px pour toute uri mock-qobuz
  // #872 : idem pour la sonde Spotify (src://mock-sp/…)
  if (req.method === "GET" && path === "/api/browse/cover") {
    const coverUri = url.searchParams.get("uri") ?? "";
    if (coverUri.startsWith("src://mock-qobuz/") || coverUri.startsWith("src://mock-sp/") || /^src:\/\/mock-deezer\/track\/(?!3$)\d+$/.test(coverUri)) { // #1138: track 3 has no picture
      res.writeHead(200, { "content-type": "image/png", "cache-control": "public, max-age=3600" });
      return res.end(PNG_1PX);
    }
    return send(404, { error: "pas de pochette pour ce dossier" });
  }
  if (req.method === "GET" && path.startsWith("/api/browse")) {
    const uri = url.searchParams.get("uri") ?? "";
    // #552 : query `?format=…` d'un item archive.org — lookup sur la base, filtre par extension
    const q = uri.indexOf("?");
    const base = q >= 0 ? uri.slice(0, q) : uri;
    const fmt = q >= 0 ? new URLSearchParams(uri.slice(q + 1)).get("format") : null;
    let list = BROWSE_MOCK[base] ? [...BROWSE_MOCK[base]] : [];
    if (fmt) {
      const exts = fmt === "dsf-dff" ? [".dsf", ".dff"] : [`.${fmt.toLowerCase()}`];
      list = list.filter((e) => !e.is_dir && exts.some((x) => e.name.toLowerCase().endsWith(x)));
    }
    // #184 : arborescence « Enregistrements radio » de la source locale mock
    if (uri === "src://mock-local/") list.push({ name: "Enregistrements radio", uri: REC_DIR, is_dir: true, size: null, format: null, is_audio: false });
    else if (uri === REC_DIR) list.push({ name: "Radio Test", uri: `${REC_DIR}Radio Test/`, is_dir: true, size: null, format: null, is_audio: false });
    else if (uri === `${REC_DIR}Radio Test/`) list = list.concat(recFiles);
    return send(200, list);
  }
  // #151 : explorateur de dossiers hôte (racines -> / -> musique -> rock)
  if (req.method === "GET" && path.startsWith("/api/fs/browse")) {
    const p = url.searchParams.get("path") ?? "";
    const FS_MOCK = {
      "": { path: "", parent: null, dirs: [{ name: "/", path: "/" }], truncated: false },
      "/": { path: "/", parent: null, dirs: [{ name: "musique", path: "/musique" }, { name: "nas", path: "/nas" }], truncated: false },
      "/musique": { path: "/musique", parent: "/", dirs: [{ name: "rock", path: "/musique/rock" }], truncated: false },
      "/nas": { path: "/nas", parent: "/", dirs: [], truncated: false },
    };
    return send(200, FS_MOCK[p] ?? { path: p, parent: "/", dirs: [], truncated: false });
  }
  if (req.method === "GET" && path.startsWith("/api/library/search")) {
    const q = (url.searchParams.get("q") ?? "").toLowerCase();
    const src = url.searchParams.get("source") ?? "";
    const match = (s) => !q || s.toLowerCase().includes(q);
    const empty = { total: 0, items: [] };
    // ?source= restreint aux résultats de cette source ; la bibliothèque locale
    // (albums/artistes/playlists/radios) n'y répond que pour source=local.
    const libOk = !src || src === "local";
    const tr = libOk ? [...tracks, ...SEARCH_TRACKS_MOCK].filter((t) => match(t.title) || match(t.artist) || match(t.album)) : [];
    const al = libOk ? [...albums, ...SEARCH_ALBUMS_MOCK].filter((a) => match(a.title) || match(a.artist)) : [];
    const ar = libOk ? SEARCH_ARTISTS_MOCK.filter((a) => match(a.name)) : [];
    const pl = libOk ? SEARCH_PLAYLISTS_MOCK.filter((p) => match(p.name)) : [];
    const ra = libOk ? SEARCH_RADIOS_MOCK.filter((r) => match(r.name)) : [];
    let items = SEARCH_SOURCES_MOCK.filter((e) => match(e.name));
    if (src) items = items.filter((e) => e.uri.startsWith(`src://${src}/`));
    // #755 : filtres archive.org (collection, années, créateur, format, tri), appliqués aux items archive.
    const sp = url.searchParams;
    if (src && sp.has("sort")) {
      const y0 = Number(sp.get("year_from") || 0), y1 = Number(sp.get("year_to") || 0) || y0 || 9999;
      let hits = ARCHIVE_FILTER_MOCK.filter((a) =>
        (!sp.get("collection") || a.collection === sp.get("collection")) &&
        (!y0 || (a.year >= Math.min(y0, y1) && a.year <= Math.max(y0, y1))) &&
        (!sp.get("creator") || a.creator.toLowerCase().includes(sp.get("creator").toLowerCase())) &&
        (!sp.get("format") || a.formats.includes(sp.get("format"))));
      const by = { downloads: (a, b) => b.downloads - a.downloads, date: (a, b) => b.year - a.year, title: (a, b) => a.name.localeCompare(b.name) }[sp.get("sort")];
      if (by) hits = hits.sort(by);
      items = hits.map((a) => ({ name: a.name, uri: `src://${src}/${a.uri ?? `item/${a.id}`}`, is_dir: true, size: null, format: null, is_audio: false }));
    }
    return send(200, {
      tracks: { total: tr.length, items: tr },
      albums: { total: al.length, items: al },
      artists: { total: ar.length, items: ar },
      playlists: { total: pl.length, items: pl },
      radios: { total: ra.length, items: ra },
      sources: { total: items.length, items },
    });
  }
  if (req.method === "GET" && path.startsWith("/api/library/facets")) return send(200, { genres: [], decades: [] });
  if (req.method === "GET" && path.startsWith("/api/library/tracks/page")) return send(200, { total: tracks.length, items: tracks });
  if (req.method === "GET" && path === "/api/library/scan/status") {
    if (mockScan.running) {
      mockScanPolls += 1;
      mockScan.scanned = Math.min(mockScan.total, mockScanPolls * 2);
      mockScan.added = mockScan.scanned;
      mockScan.current = `Album A/t${mockScan.scanned}.wav`;
      if (mockScanPolls >= 3) { mockScan.running = false; mockScan.phase = "done"; mockScan.finished_at = Date.now() / 1000 | 0; }
    }
    return send(200, mockScan);
  }
  if (req.method === "GET" && path.startsWith("/api/listens/stats")) {
    return send(200, { period: "30d", total: 0, top_tracks: [], top_artists: [], top_albums: [] });
  }

  let body = "";
  for await (const chunk of req) body += chunk;
  let data = {};
  try { data = body ? JSON.parse(body) : {}; } catch { /* body non JSON */ }

  if (req.method === "POST" && path === "/api/library/scan") {
    // #319 : démarre un scan simulé de 5 fichiers, terminé après 3 polls de statut
    const scanned = mockSources.find((s) => s.id === data?.source_id);
    mockScan = { ...scanIdle(), running: true, source_id: data?.source_id ?? null, source_name: scanned?.name ?? null, total: 5, phase: "probe", current: "Album A/t0.wav" };
    mockScanPolls = 0;
    return send(200, mockScan);
  }

  if (req.method === "POST" && path === "/api/player/next") {
    // Flow #120 : next manuel avant 90 % de la piste = skip pénalisé.
    const cur = state.current;
    const dur = state.duration_secs > 0 ? state.duration_secs : cur?.duration_secs ?? 0;
    if (state.status === "playing" && cur && dur > 0 && state.position_secs < dur * 0.9) {
      skips[cur.id] = (skips[cur.id] ?? 0) + 1;
    }
    return send(200, setCurrent((state.queue_index ?? -1) + 1));
  }
  if (req.method === "POST" && path === "/api/flow") {
    const n = Math.max(20, Math.min(500, data.limit ?? 50));
    const gen = genFlow(n);
    state.queue = gen;
    flow = { active: true, started_at: Date.now() / 1000 | 0, generated_at: Date.now() / 1000 | 0, count: gen.length, seed: data.seed ?? null };
    broadcast();
    return send(200, Object.assign(flowStatus(), { state: setCurrent(0) }));
  }
  if (req.method === "POST" && path === "/api/flow/stop") { flow = { ...flow, active: false }; return send(200, flowStatus()); }
  if (req.method === "POST" && path === "/api/flow/refresh") {
    if (flow.active && state.status === "playing") {
      const cur = state.current;
      const gen = genFlow(Math.max(20, flow.count || 50)).filter((t) => t.id !== cur?.id);
      state.queue = cur ? [cur, ...gen] : gen;
      state.queue_index = cur ? 0 : null;
      flow.generated_at = Date.now() / 1000 | 0;
      flow.count = gen.length;
      broadcast();
    }
    return send(200, flowStatus());
  }
  if (req.method === "POST" && path === "/api/player/prev") return send(200, setCurrent((state.queue_index ?? 1) - 1));
  if (req.method === "POST" && path === "/api/player/pause") { state.status = "paused"; broadcast(); return send(200, state); }
  if (req.method === "POST" && path === "/api/player/resume") { if (state.current) state.status = "playing"; broadcast(); return send(200, state); }
  if (req.method === "POST" && path === "/api/player/stop") { state.status = "stopped"; state.current = null; broadcast(); return send(200, state); }
  if (req.method === "POST" && path === "/api/player/play") {
    if (Array.isArray(data.queue)) {
      state.queue = data.queue;
      return send(200, setCurrent(data.index ?? 0));
    }
    let t = state.queue.find((x) => x.uri === data.uri || x.id === data.track_id);
    if (!t && typeof data.uri === "string") {
      // lecture par URI brut (fichier de Parcourir / source externe, #209) :
      // comme le vrai serveur, on matérialise une piste et on la joue
      t = { ...tracks[0], id: `uri-${state.queue.length}`, title: data.title || data.uri, uri: data.uri };
      state.queue.push(t);
    }
    if (t) return send(200, setCurrent(state.queue.indexOf(t)));
    return send(404, { error: "mock: piste inconnue" });
  }
  if (req.method === "POST" && path === "/api/spotify/resolve") {
    // #582: a library copy keeps its URI, the other tracks wait for playback as spotify:track:<id>
    if (!/open\.spotify\.com\/|^spotify:/.test(String(data.url ?? ""))) {
      return send(400, { error: `lien Spotify non reconnu : ${data.url}` });
    }
    const fromSpotify = { ...tracks[1], id: "sp1", uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT", source_id: "spotify", format: null };
    // #872: when a Spotify probe source exists, the response also carries the
    // browse URI of the same link on the probe (30 s previews), like the real
    // server (auris-web spotify_links.rs probe_browse_uri).
    const m = /^(?:https?:\/\/open\.spotify\.com\/(?:intl-[a-z-]+\/)?(?:embed\/)?|spotify:)(track|album|playlist|artist)[/:]([A-Za-z0-9]{22})/i.exec(String(data.url ?? "").trim());
    const probe = mockSources.find((s) => s.kind === "spotifyprobe" && s.enabled !== false);
    const probe_uri = m && probe ? `src://${probe.id}/${m[1].toLowerCase()}/${m[2]}` : null;
    // #852: the album view header (cover, artist, year), like spotify_links.rs LinkTracks
    if (m && m[1].toLowerCase() === "album") {
      return send(200, { kind: "album", name: "Album Test", artist: "Artiste Test", year: 1987, cover_url: "/api/library/cover/t1", tracks: [tracks[0], fromSpotify], probe_uri });
    }
    return send(200, { kind: "playlist", name: "Playlist Test", artist: "Spotify", cover_url: "/api/library/cover/t1", tracks: [tracks[0], fromSpotify], probe_uri });
  }
  // #832: copies of a Spotify track, and the local memory of the chosen one
  if (req.method === "GET" && path === "/api/spotify/candidates") {
    const uri = url.searchParams.get("uri") ?? "";
    if (!/^spotify:track:|open\.spotify\.com\/track\//.test(uri)) return send(400, { error: `URI invalide: ${uri}` });
    const chosen = spotifyMatches.get(uri) ?? null;
    const candidates = [
      { source_id: "yt", source_name: "YouTube", uri: "src://yt/video/dQw4w9WgXcQ", title: "Rick Astley - Never Gonna Give You Up (Official Video)", duration_secs: 213, duration_gap_secs: 0, accepted: true },
      { source_id: "yt", source_name: "YouTube", uri: "src://yt/video/live1988", title: "Rick Astley - Never Gonna Give You Up (Live 1988)", duration_secs: 230, duration_gap_secs: 17, accepted: false },
    ].map((c) => ({ ...c, chosen: c.uri === chosen }));
    return send(200, candidates.sort((a, b) => Number(b.chosen) - Number(a.chosen)));
  }
  if (req.method === "PUT" && path === "/api/spotify/match") {
    if (!/^spotify:track:|open\.spotify\.com\/track\//.test(String(data.uri ?? "")) || !String(data.chosen ?? "").trim()) {
      return send(400, { error: `URI invalide: ${data.uri}` });
    }
    spotifyMatches.set(data.uri, String(data.chosen).trim());
    return send(200, { uri: data.uri, chosen: String(data.chosen).trim() });
  }
  if (req.method === "DELETE" && path === "/api/spotify/match") {
    return send(200, { removed: spotifyMatches.delete(url.searchParams.get("uri") ?? "") });
  }
  if (req.method === "POST" && path === "/api/player/repeat") { state.repeat = data.mode; broadcast(); return send(200, state); }
  if (req.method === "POST" && path === "/api/player/shuffle") { state.shuffle = !!data.enabled; broadcast(); return send(200, state); }
  if (req.method === "POST" && path === "/api/player/volume") { state.volume = data.volume; return send(200, state); }
  if (req.method === "POST" && path === "/api/player/mute") { state.muted = !!data.muted; return send(200, state); }
  if (req.method === "POST" && path === "/api/player/seek") { state.position_secs = data.secs; broadcast(); return send(200, state); }
  if (req.method === "POST" && path === "/api/queue/append") {
    const uris = Array.isArray(data.uris) ? data.uris : [];
    const added = uris.map((u, i) => {
      const t = { ...tracks[0], id: `q${state.queue.length + i}`, title: `Ajout ${state.queue.length + i + 1}`, uri: u };
      state.queue.push(t);
      return t;
    });
    broadcast();
    return send(200, { added: added.length, state });
  }
  if (req.method === "POST" && path === "/api/queue/clear") { state.queue = []; state.queue_index = null; state.current = null; broadcast(); return send(200, state); }
  // #432 : réordonnancement persistant de la file
  if (req.method === "POST" && path === "/api/queue/move") {
    const from = Number(data.from), to = Number(data.to);
    if (!Number.isInteger(from) || !Number.isInteger(to) || from < 0 || to < 0 || from >= state.queue.length || to >= state.queue.length) {
      return send(400, { error: "queue move: index hors limites" });
    }
    const [mv] = state.queue.splice(from, 1);
    state.queue.splice(to, 0, mv);
    const qi = state.queue_index;
    if (qi === from) state.queue_index = to;
    else if (from < qi && to >= qi) state.queue_index = qi - 1;
    else if (to <= qi && from > qi) state.queue_index = qi + 1;
    state.current = state.queue[state.queue_index ?? -1] ?? null;
    broadcast();
    return send(200, state);
  }
  if (req.method === "DELETE" && path.startsWith("/api/queue/")) {
    const i = Number(path.split("/").pop());
    if (Number.isInteger(i) && i >= 0 && i < state.queue.length) state.queue.splice(i, 1);
    return send(200, setCurrent(state.queue_index ?? 0));
  }
  if (req.method === "POST" && path === "/api/mix") {
    return send(200, { tracks: tracks.filter((t) => t.id !== data.id).map((t) => ({ ...t, id: `mix-${t.id}` })) });
  }
  if (req.method === "POST" && path === "/api/radios/radio-live/play") return send(200, goLive());
  if (req.method === "POST" && path === "/api/radios/play-url") return send(200, goLive());
  if (req.method === "POST" && path === "/api/radio/record/start") {
    rec = { recording: true, url: data.url ?? radioTrack.uri, started_at: 1, elapsed_secs: 0, current_title: null, bytes_written: 0, files: [], output_dir: "/data/records", error: null };
    return send(200, rec);
  }
  if (req.method === "POST" && path === "/api/radio/record/stop") {
    rec = { ...rec, recording: false, files: ["/data/records/radio-live-1.mp3"] };
    return send(200, rec);
  }
  if (req.method === "DELETE" && path === "/api/radio/record/file") {
    const uri = url.searchParams.get("uri") ?? "";
    const before = recFiles.length;
    recFiles = recFiles.filter((f) => f.uri !== uri);
    if (recFiles.length === before) return send(404, { error: "fichier introuvable" });
    return send(200, { removed: uri });
  }
  // #208 : supprime un fichier quelconque d'une source locale mock
  if (req.method === "DELETE" && path === "/api/browse/file") {
    const uri = url.searchParams.get("uri") ?? "";
    let removed = false;
    for (const k of Object.keys(BROWSE_MOCK)) {
      const before = BROWSE_MOCK[k].length;
      BROWSE_MOCK[k] = BROWSE_MOCK[k].filter((e) => e.uri !== uri);
      if (BROWSE_MOCK[k].length !== before) removed = true;
    }
    const rb = recFiles.length;
    recFiles = recFiles.filter((f) => f.uri !== uri);
    if (recFiles.length !== rb) removed = true;
    if (!removed) return send(404, { error: "fichier introuvable" });
    return send(200, { removed: uri });
  }
  if (req.method === "POST" && path === "/api/downloads") {
    const job = {
      id: `dl${downloadsJobs.length + 1}`,
      uri: String(data.uri ?? ""),
      source_id: "archive",
      title: "Morceau DL",
      artist: "Artiste Test",
      album: "",
      file_name: "morceau-dl.mp3",
      status: "queued",
      total_bytes: 1000000,
      done_bytes: 0,
      progress: 0,
      error: null,
      created_at: Date.now(),
      finished_at: null,
    };
    downloadsJobs.push(job);
    return send(200, job);
  }
  if (req.method === "POST" && path.startsWith("/api/downloads/") && path.endsWith("/action")) {
    const id = path.split("/")[3];
    const j = downloadsJobs.find((x) => x.id === id) ?? null;
    if (j) {
      if (data.action === "pause") j.status = "paused";
      else if (data.action === "resume" || data.action === "retry") { j.status = "queued"; j.error = null; }
      else if (data.action === "cancel") j.status = "cancelled";
    }
    return send(200, { ok: true, job: j });
  }
  if (req.method === "DELETE" && path.startsWith("/api/downloads/")) {
    const id = path.split("/")[3];
    downloadsJobs = downloadsJobs.filter((x) => x.id !== id);
    return send(200, { ok: true });
  }
  if (req.method === "PUT" && path === "/api/settings") {
    const prev = {
      appearance: settings.appearance,
      system: { ...settings.system },
      lastfm: { ...settings.lastfm },
      listenbrainz: { ...settings.listenbrainz },
      spotify: { ...settings.spotify },
    };
    for (const k of Object.keys(data)) settings[k] = data[k];
    // fusion de appearance : un PUT partiel ne doit pas vider theme_settings (#155)
    if (data.appearance) settings.appearance = { ...prev.appearance, ...data.appearance };
    // #590: preserve stored secrets whenever the client echoes "********"
    if (data.system) {
      settings.system = {
        ...settings.system,
        access_token: keepOptStr(data.system.access_token, prev.system.access_token),
      };
    }
    if (data.lastfm) {
      settings.lastfm = {
        ...settings.lastfm,
        api_key: keepStr(data.lastfm.api_key, prev.lastfm.api_key),
        shared_secret: keepStr(data.lastfm.shared_secret, prev.lastfm.shared_secret),
        session_key: keepStr(data.lastfm.session_key, prev.lastfm.session_key),
      };
    }
    if (data.listenbrainz) {
      settings.listenbrainz = {
        ...settings.listenbrainz,
        user_token: keepStr(data.listenbrainz.user_token, prev.listenbrainz.user_token),
      };
    }
    if (data.spotify) {
      settings.spotify = {
        ...settings.spotify,
        password: keepStr(data.spotify.password, prev.spotify.password),
      };
    }
    return send(200, maskSettingsOut(settings));
  }
  if (req.method === "DELETE" && path === "/api/stream-cache") {
    return send(200, {
      enabled: settings.playback.stream_cache_enabled,
      bytes: 0,
      files: 0,
      quota_bytes: 2 * 1024 * 1024 * 1024,
    });
  }
  // #155 : toggles des modules core (validation + persistance côté mock)
  if (req.method === "PUT" && path === "/api/settings/modules") {
    const mods = ["flow", "automix", "sing", "cover_flow", "ai_badge", "rich_presence", "offline"];
    for (const m of mods) {
      if (typeof data?.[m] !== "boolean") return send(400, { error: `module ${m} manquant ou non booléen` });
    }
    settings.modules = { ...settings.modules, ...Object.fromEntries(mods.map((m) => [m, data[m]])) };
    return send(200, settings.modules);
  }
  // #155 : asset local d'un pack de thème installé (aperçu / schéma)
  const assetMatch = path.match(/^\/api\/packs\/theme-asset\/([a-z0-9-]+)\.(png|json)$/);
  if (req.method === "GET" && assetMatch) {
    const [, id, ext] = assetMatch;
    const pack = installedThemes.find((t) => t.id === id);
    if (!pack) return send(404, { error: "pack introuvable" });
    if (ext === "json" && pack.has_settings) {
      return send(200, { id, name: pack.name, version: pack.version ?? "1.0.0", settings: [{ key: "accent", label: "Accent", type: "color", default: "#FF4081" }] });
    }
    if (ext === "png" && pack.preview) {
      res.writeHead(200, { "content-type": "image/png" });
      return res.end(Buffer.from([0x89, 0x50, 0x4e, 0x47]));
    }
    return send(404, { error: "asset introuvable" });
  }
  // #155 : installer + activer un thème depuis le catalogue
  const themeMatch = path.match(/^\/api\/themes\/([a-z0-9-]+)\/install-from-catalog$/);
  if (req.method === "POST" && themeMatch) {
    const id = themeMatch[1];
    const entry = THEMES_MOCK.themes.find((t) => t.id === id);
    if (!entry) return send(404, { error: `thème absent du catalogue: ${id}` });
    if (installedThemes.some((t) => t.id === id)) return send(409, { error: `thème déjà installé: ${id}` });
    const pack = { id: entry.id, name: entry.name, builtin: false, preview: !!entry.preview_url, has_settings: true };
    installedThemes.push(pack);
    settings.appearance.theme = id;
    return send(200, { pack, activated: true });
  }
  // #154 : installation depuis le catalogue communautaire
  const ifcMatch = path.match(/^\/api\/plugins\/([^/]+)\/install-from-catalog$/);
  if (req.method === "POST" && ifcMatch) {
    const id = decodeURIComponent(ifcMatch[1]);
    const entry = CATALOG_MOCK.plugins.find((p) => p.id === id);
    if (!entry) return send(404, { error: `plugin absent du catalogue: ${id}` });
    if (installedPlugins.some((p) => p.id === id)) return send(409, { error: `plugin déjà installé: ${id}` });
    const info = {
      id: entry.id, name: entry.name, version: entry.version, category: entry.category,
      authors: entry.authors, license: entry.license, homepage: entry.homepage,
      description: entry.description, min_auris: entry.min_auris,
      dir: `/data/auris/plugins/${entry.id}`, bin: entry.bin, enabled: true, running: false, last_error: null,
    };
    installedPlugins.push(info);
    broadcast();
    return send(200, info);
  }
  if (req.method === "POST" && path === "/api/plugins/install") {
    const p = String(data.path ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
    const id = p.split("/").pop() || "plugin";
    const info = {
      id, name: id, version: "0.1.0", category: "ui", authors: [], license: "AGPL-3.0-only",
      homepage: null, description: null, min_auris: null, dir: p, bin: id, enabled: true, running: false, last_error: null,
    };
    installedPlugins.push(info);
    return send(200, info);
  }
  const plugAct = path.match(/^\/api\/plugins\/([^/]+)\/(enable|disable|test|call)$/);
  if (req.method === "POST" && plugAct) {
    const id = decodeURIComponent(plugAct[1]);
    const p = installedPlugins.find((x) => x.id === id);
    if (!p) return send(404, { error: `plugin inconnu: ${id}` });
    if (plugAct[2] === "enable") p.enabled = true;
    if (plugAct[2] === "disable") p.enabled = false;
    if (plugAct[2] === "test") return send(200, { manifest: { id: p.id }, capabilities: [] });
    return send(200, p);
  }
  if (req.method === "DELETE" && /^\/api\/plugins\/[^/]+$/.test(path)) {
    const id = decodeURIComponent(path.split("/")[3]);
    installedPlugins = installedPlugins.filter((x) => x.id !== id);
    return send(200, { uninstalled: id });
  }
  // #152 : extraction d'archive .zip (dossier « album » ajouté au listing parent)
  const extractMatch = path.match(/^\/api\/sources\/([^/]+)\/extract(\/status)?$/);
  if (req.method === "GET" && extractMatch && extractMatch[2]) {
    return send(200, { uri: "", bytes_done: 0, bytes_total: 0, done: true, error: null });
  }
  if (req.method === "POST" && extractMatch && !extractMatch[2]) {
    const uri = data?.uri ?? "";
    if (!/\.zip$/i.test(uri)) return send(400, { error: "archive .zip introuvable" });
    const parentUri = uri.slice(0, uri.lastIndexOf("/")) + "/";
    if (BROWSE_MOCK[parentUri] && !BROWSE_MOCK[parentUri].some((e) => e.name === "album")) {
      BROWSE_MOCK[parentUri].push({ name: "album", uri: `${parentUri}album/`, is_dir: true, size: null, format: null, is_audio: false });
    }
    return send(200, { archive: uri, dest: `${parentUri}album`, files: 3, bytes: 12345678 });
  }
  if (req.method === "POST" && path === "/api/sources") {
    lastSourceWrite = data;
    const s = { ...(data ?? {}) };
    mockSources.push(s);
    broadcast();
    return send(200, s);
  }
  if (req.method === "PUT" && /^\/api\/sources\/[^/]+$/.test(path)) {
    // #314 : édition d'une source -> le mock met à jour la source + re-sonde
    const id = decodeURIComponent(path.split("/")[3]);
    lastSourceWrite = { ...(data ?? {}), id };
    const i = mockSources.findIndex((x) => x.id === id);
    if (i >= 0) mockSources[i] = { ...mockSources[i], ...(data ?? {}), id };
    else mockSources.push({ ...(data ?? {}), id });
    broadcast();
    return send(200, mockSources[i] ?? { ...(data ?? {}), id });
  }
  if (req.method === "GET" && path === "/api/__test/last-source") return send(200, lastSourceWrite);
  if (req.method === "POST" && path.startsWith("/api/sources/") && path.endsWith("/probe")) {
    const id = path.split("/")[3];
    return send(200, { source_id: id, ok: true, latency_ms: 87, bytes_read: 262144, detail: "OK, 262144 octets lus", checked_at: Date.now() / 1000 | 0 });
  }
  if (req.method === "POST" && path.startsWith("/api/sources/") && path.endsWith("/move")) {
    // #464 : supporte `to` (index cible, drag & drop) et `dir` (rétro-compat)
    const id = decodeURIComponent(path.split("/")[3]);
    const i = mockSources.findIndex((s) => s.id === id);
    if (i < 0) return send(404, { error: "source inconnue" });
    if (data.to !== undefined && data.to !== null) {
      const to = Math.max(0, Math.min(Number(data.to) || 0, mockSources.length - 1));
      const [mv] = mockSources.splice(i, 1);
      mockSources.splice(to, 0, mv);
    } else if (Number.isInteger(Number(data.dir))) {
      const np = i + Number(data.dir);
      if (np >= 0 && np < mockSources.length) {
        const [mv] = mockSources.splice(i, 1);
        mockSources.splice(np, 0, mv);
      }
    }
    return send(200, { id, order: mockSources.map((s) => s.id) });
  }
  if (req.method === "POST" && path.startsWith("/api/sources/") && path.endsWith("/oauth/start")) {
    const id = decodeURIComponent(path.split("/")[3]);
    mockOauth.add(id);
    // #507 : clés camelCase comme le vrai backend (StartResponse serde camelCase) — le snake_case masquait le bug about:blank
    return send(200, { authorizeUrl: `https://login.tidal.com/authorize?client_id=mock&redirect_uri=${encodeURIComponent("http://127.0.0.1:4242/callback")}&response_type=code`, redirectUri: "http://127.0.0.1:4242/callback", port: 4242 });
  }
  if (req.method === "GET" && path.startsWith("/api/sources/") && path.endsWith("/oauth/status")) {
    const id = decodeURIComponent(path.split("/")[3]);
    // #290 : mockOauthExpired simule une session expirée (renouvellement refusé)
    return send(200, { connected: mockOauth.has(id), expiresAt: mockOauthExpired.has(id) ? 1000 : null, expired: mockOauthExpired.has(id), canRefresh: mockOauth.has(id) && !mockOauthExpired.has(id), pending: false });
  }
  if (req.method === "POST" && path.startsWith("/api/sources/") && path.endsWith("/oauth/logout")) {
    mockOauth.delete(decodeURIComponent(path.split("/")[3]));
    return send(200, { connected: false });
  }
  // #289/#540 — token collé (Qobuz userAuthToken, Tidal accessToken) : « GOOD » accepté (source marquée connectée), sinon 400.
  if (req.method === "POST" && path.startsWith("/api/sources/") && path.endsWith("/oauth/token")) {
    const id = decodeURIComponent(path.split("/")[3]);
    const tok = String(data.userAuthToken ?? data.accessToken ?? "").trim();
    if (!tok || tok === "BAD") return send(400, { error: "oauth/token: token refusé par Qobuz (HTTP 401) — collez un nouveau token" }); // 400, pas 401 : un 401 déclenche l'écran de login (#97)
    mockOauth.add(id);
    return send(200, { connected: true, user: "testeur@example.com" });
  }
  // #538 — sonde de lecture : OK si la source est « connectée » (token GOOD), sinon 400.
  if (req.method === "POST" && path.startsWith("/api/sources/") && path.endsWith("/test-playback")) {
    const id = decodeURIComponent(path.split("/")[3]);
    if (!mockSources.some((s) => s.id === id)) return send(404, { error: "source inconnue" });
    if (!mockOauth.has(id)) return send(400, { error: "qobuz: non connecté — collez un user_auth_token" });
    return send(200, {
      ok: true,
      track_id: String(data.trackId ?? "123"),
      track: data.trackId ? null : "Miles Davis — So What",
      format: { kind: "pcm", sample_rate: 192000, bits: 24, channels: 2 },
      url_ok: true,
    });
  }
  // hooks réservés aux tests e2e
  if (req.method === "POST" && path === "/api/system/update") {
    // #199/#380 : le mock installe « la dernière release » quand __test/set-update
    // déclare une mise à jour disponible, sinon aucune mise à jour.
    // #418 : mockUpdate.install_error force un échec d'install (HTTP 500).
    if (mockUpdate && mockUpdate.install_error) {
      return send(500, { error: mockUpdate.install_error });
    }
    if (mockUpdate && mockUpdate.update_available) {
      // apres install, la version courante devient la derniere publiee
      const info = { ...mockUpdate, update_available: false, current_version: mockUpdate.latest_version };
      mockUpdate = info;
      return send(200, { updated: true, info, restart_required: true });
    }
    return send(200, { updated: false, error: "mock: aucune mise à jour", restart_required: false });
  }
  if (req.method === "POST" && path === "/api/system/update/channel") {
    // #309 : le mock accepte le changement de canal
    mockChannel = data.channel === "nightly" ? "nightly" : "stable";
    return send(200, { ok: true, channel: mockChannel });
  }
  if (req.method === "POST" && path === "/api/system/update/restart") {
    // #309 : simule le redémarrage du service
    return send(200, { ok: true, message: "service auris redémarré (mock)" });
  }
  if (req.method === "POST" && path === "/api/ytdlp/install") {
    // #200 : simule le téléchargement dans <data_dir>/bin
    ytdlp = { installed: true, version: "2026.01.01", path: "/data/auris/bin/yt-dlp", source: "data", managed_path: "/data/auris/bin/yt-dlp" };
    return send(200, { installed: true, version: "2026.01.01", path: "/data/auris/bin/yt-dlp", asset: "yt-dlp", release: "2026.01.01" });
  }
  // #874 : installation du binaire Tailscale géré par Auris
  if (req.method === "POST" && path === "/api/remote-access/tailscale/install") {
    tsInstalled = true;
    return send(200, { installed: true, version: "1.106.7", path: "/data/auris/bin/tailscale", release: "1.106.7" });
  }
  // #874 : « tailscale up » headless — le mock renvoie l'URL de login
  if (req.method === "POST" && path === "/api/remote-access/tailscale/up") {
    // #880 : une machine déjà authentifiée (not_published / ready) répond ok, sans URL
    if (remoteState === "not_published" || remoteState === "ready") return send(200, { ok: true, output: "" });
    return send(200, { ok: false, output: `To authenticate, visit:\n\n\t${TAILSCALE_LOGIN_URL}\n`, login_url: TAILSCALE_LOGIN_URL });
  }
  // #874 : « tailscale serve » — le mock publie Auris (état ready)
  if (req.method === "POST" && path === "/api/remote-access/tailscale/serve") {
    remoteState = "ready";
    return send(200, { ok: true, output: "" });
  }
  // #1131: { ms } without a server: sockets dropped, then no upgrade and no answer. 0 ends it.
  if (req.method === "POST" && path === "/api/__test/cut") {
    cutUntil = Date.now() + JSON.parse(body || "{}").ms;
    if (cutUntil > Date.now()) for (const client of wss.clients) client.terminate();
    return send(200, { ok: true });
  }
  // #1131: another build of the server, as after an update
  if (req.method === "POST" && path === "/api/__test/build") { mockGit = JSON.parse(body || "{}").git ?? MOCK_GIT; return send(200, { ok: true }); }
  if (req.method === "GET" && path === "/api/__test/raw-settings") return send(200, settings);
  if (req.method === "POST" && path === "/api/__test/reset") { settings.appearance = structuredClone(DEFAULT_APPEARANCE); settings.system.access_token = null; settings.system.behind_tls_proxy = false; settings.lastfm = {}; settings.listenbrainz = {}; settings.spotify = {}; settings.network = { ...NETWORK_DEFAULT }; mpdError = null; state = initialState(); rec = { recording: false, url: null, started_at: null, elapsed_secs: 0, current_title: null, bytes_written: 0, files: [], output_dir: null, error: null }; recFiles = recFilesInit(); resetBrowseMock(); flow = { active: false, started_at: null, generated_at: null, count: 0, seed: null }; skips = {}; ytdlp = ytdlpInit(); tsInstalled = false; mockChannel = "stable"; mockUpdate = null; mockGit = MOCK_GIT; cutUntil = 0; mockSources = []; mockLibrary = null; lastSourceWrite = null; mockHealth = []; mockScan = scanIdle(); mockScanPolls = 0; mockOauth = new Set(); mockOauthExpired = new Set(); mockPins = { albums: [], playlists: [], radios: [] }; mockPlaylists = []; installedPlugins = []; installedThemes = []; mockShares = []; remoteState = REMOTE_DEFAULT; btState = BT_IDLE; castState = CAST_IDLE; mockTarget = null; mrState = { self_id: "mock-self", self_name: "Auris Mock", peers: [], groups: [], clocks: [] }; broadcast(); return send(200, state); }
  // #1059: { artists: 805, albums: 1289 } fills the library with that many entries
  if (req.method === "POST" && path === "/api/__test/mock-library") { mockLibrary = bigLibrary(data); return send(200, { ok: true }); }
  if (req.method === "POST" && path === "/api/__test/set-update") {
    // #309 : force le payload de GET /api/system/update (ex. erreur de check)
    mockUpdate = data.update ?? null;
    return send(200, { ok: true });
  }
  if (req.method === "POST" && path === "/api/pins/toggle") {
    // l'API envoie le kind au singulier ("playlist"), le mock stocke au pluriel
    const key = { album: "albums", playlist: "playlists", radio: "radios" }[data.kind] ?? data.kind;
    const arr = mockPins[key] ?? [];
    const i = arr.indexOf(data.id);
    if (i >= 0) arr.splice(i, 1); else arr.push(data.id);
    broadcast();
    return send(200, { kind: data.kind, id: data.id, pinned: i < 0 });
  }
  if (req.method === "POST" && path.startsWith("/api/playlists/") && path.endsWith("/play")) {
    const pid = decodeURIComponent(path.slice("/api/playlists/".length, -"/play".length));
    const pl = mockPlaylists.find((p) => p.id === pid);
    const firstId = pl?.track_ids?.[0];
    const idx = firstId ? state.queue.findIndex((x) => x.id === firstId) : 0;
    return send(200, setCurrent(idx >= 0 ? idx : 0));
  }
  // #672: the body overrides the state (another ICY title, position…)
  if (req.method === "POST" && path === "/api/__test/live") return send(200, goLive(JSON.parse(body || "{}")));
  // #850 : force l'état Tailscale servi par /api/remote-access (e2e + captures)
  if (req.method === "POST" && path === "/api/__test/remote-access") {
    if (!REMOTE_STATES.includes(data?.state)) return send(400, { error: "state inconnu" });
    remoteState = data.state;
    return send(200, remoteAccessBody(remoteState, settings));
  }
  // #1087: the MPD port taken by another program, and the switches back on
  if (req.method === "POST" && path === "/api/__test/music-apps") {
    settings.network = { ...NETWORK_DEFAULT };
    mpdError = data?.mpd_error ?? null;
    return send(200, musicAppsBody(settings.network, mpdError));
  }
  // #34 : surcharge le statut Bluetooth (screenshots avant/apres)
  if (req.method === "POST" && path === "/api/__test/mock-bluetooth") { btState = { ...BT_IDLE, ...JSON.parse(body || "{}") }; return send(200, btState); }
  // #28 : surcharge le statut Chromecast (screenshots avant/apres)
  if (req.method === "POST" && path === "/api/__test/mock-cast") { castState = { ...CAST_IDLE, ...JSON.parse(body || "{}") }; return send(200, castState); }
  if (req.method === "POST" && (path === "/api/cast/scan" || path === "/api/cast/add" || path === "/api/cast/connect" || path === "/api/cast/disconnect")) {
    if (path === "/api/cast/add" && data?.host) {
      const host = String(data.host).split(":")[0];
      const dev = { id: `manual:${host}:8009`, name: data.name ?? host, host, port: 8009, model: "", txt: [] };
      if (!castState.devices.some((d) => d.id === dev.id)) castState.devices = [...castState.devices, dev];
    }
    if (path === "/api/cast/connect" && data?.id) {
      const dev = castState.devices.find((d) => d.id === data.id);
      if (dev) castState.active = { device: dev, state: { open: true, receiver: { apps: [{ transport_id: "web-mock" }] }, media: null } };
    }
    if (path === "/api/cast/disconnect") castState.active = null;
    return send(200, castState);
  }
  if (req.method === "POST" && path === "/api/cast/output") {
    const dev = castState.devices.find((d) => d.id === data?.id);
    if (!dev) return send(400, { error: `périphérique cast inconnu: ${data?.id ?? ""}` });
    state.output_mode = "cast";
    state.audio_device = `cast:${dev.name}`;
    castState.active = { device: dev, state: { open: true, receiver: { apps: [{ transport_id: "web-mock" }] }, media: { media_session_id: 42 } } };
    broadcast();
    return send(200, state);
  }
  if (req.method === "POST" && path === "/api/cast/stop") {
    state.output_mode = "local";
    state.audio_device = null;
    castState.active = null;
    broadcast();
    return send(200, state);
  }
  if (req.method === "POST" && path === "/api/__test/mock-sources") {
    const b = JSON.parse(body || "{}");
    mockSources = Array.isArray(b.sources) ? b.sources : [];
    mockHealth = Array.isArray(b.health) ? b.health : Object.values(b.health ?? {});
    return send(200, { count: mockSources.length });
  }
  // #290 : marque une source comme « session expirée » (statut OAuth expired=true)
  if (req.method === "POST" && path === "/api/__test/oauth-expire") {
    const b = JSON.parse(body || "{}");
    if (b.expired === false) mockOauthExpired.delete(String(b.id ?? ""));
    else { mockOauth.add(String(b.id ?? "")); mockOauthExpired.add(String(b.id ?? "")); }
    return send(200, { expired: mockOauthExpired.has(String(b.id ?? "")) });
  }
  if (req.method === "GET" && path.startsWith("/api/packs/theme/")) {
    const id = path.slice("/api/packs/theme/".length).replace(/\.css$/i, "");
    if (!/^[a-z0-9-]+$/.test(id)) return send(404, { error: "pack de thème invalide" });
    try {
      const content = await readFile(join(DIST, "themes", `${id}.css`));
      res.writeHead(200, { "content-type": "text/css; charset=utf-8" });
      return res.end(content);
    } catch {
      return send(404, { error: `pack de thème inconnu: ${id}` });
    }
  }
  // --- #371 : handlers des routes /api/* restantes (filet check-mock-routes.mjs) ---
  if (req.method === "GET" && path === "/api/system/logs") {
    res.writeHead(200, { "content-type": "text/plain; charset=utf-8" });
    return res.end("[mock] auris démarré\n[mock] aucune erreur\n");
  }
  if (req.method === "GET" && (path.startsWith("/api/library/cover/") || path.startsWith("/api/library/album_image/") || path.startsWith("/api/library/artist_image/") || path.startsWith("/api/artist_image/name/"))) {
    if (path.endsWith("/nocover")) { res.writeHead(204); return res.end(); }
    if (path.endsWith("/noimage")) return send(404, { error: "pas d'image externe" });
    // Like get_cover: embedded covers carry no cache header (#1059).
    res.writeHead(200, { "content-type": "image/png", ...(path.startsWith("/api/library/cover/") ? {} : { "cache-control": "public, max-age=3600" }) });
    return res.end(PNG_1PX);
  }
  if (req.method === "GET" && /^\/api\/library\/tracks\/[^/]+$/.test(path)) {
    const id = decodeURIComponent(path.split("/")[4]);
    const t = tracks.find((x) => x.id === id);
    return t ? send(200, t) : send(404, { error: `piste inconnue: ${id}` });
  }
  if (req.method === "GET" && /^\/api\/library\/albums\/[^/]+\/export$/.test(path)) return send(200, { ok: true, note: "mock : export non simulé" });
  if (req.method === "GET" && /^\/api\/library\/albums\/[^/]+$/.test(path)) {
    const id = decodeURIComponent(path.split("/")[4]);
    const a = albums.find((x) => x.id === id);
    if (!a) return send(404, { error: `album inconnu: ${id}` });
    return send(200, { album: a, tracks, cover_url: null });
  }
  if (req.method === "GET" && /^\/api\/library\/artists\/[^/]+$/.test(path)) {
    const id = decodeURIComponent(path.split("/")[4]);
    return send(200, { artist: { id, name: "Artiste Test", album_count: albums.length, cover_track_id: null }, albums, tracks, genres: [], year_min: null, year_max: null, duration_secs: 0, bio: null, cover_url: null });
  }
  if (req.method === "GET" && /^\/api\/library\/artist_info\/[^/]+$/.test(path)) {
    const id = decodeURIComponent(path.split("/")[5]);
    return send(200, { artist_id: id, name: "Artiste Test", mbid: null, mb: null, similar: [], discography: [], bio: null, bio_image: null, images: [], source: "mock" });
  }
  if (req.method === "GET" && path === "/api/lyrics/lookup") {
    const q = new URL(req.url, "http://x").searchParams;
    const hit = q.get("artist") === "Artiste Live" && q.get("title") === "Morceau Live";
    return send(200, hit
      ? { track_id: null, source: "lrclib", plain: "Première ligne\nDeuxième ligne", synced: [[1, "Première ligne"], [5, "Deuxième ligne"]] }
      : { track_id: null, source: "none", plain: null, synced: [] });
  }
  if (req.method === "GET" && (/^\/api\/lyrics\/[^/]+$/.test(path) || /^\/api\/track_lyrics\/[^/]+$/.test(path))) {
    const id = decodeURIComponent(path.split("/").pop());
    return send(200, { track_id: id, source: "none", plain: null, synced: [] });
  }
  if (req.method === "GET" && /^\/api\/infos\/[^/]+$/.test(path)) {
    const id = decodeURIComponent(path.split("/")[3]);
    const c = state.current?.id === id ? state.current : tracks.find((x) => x.id === id);
    if (!c) return send(404, { error: `piste inconnue: ${id}` });
    return send(200, { track_id: c.id, title: c.title, artist: c.artist, album: c.album, album_artist: c.album_artist, track_number: c.track_number, disc_number: c.disc_number, year: c.year, genre: c.genre, duration_secs: c.duration_secs, format: c.format, bpm: null, comment: null, mix: null, default_format: null });
  }
  if (req.method === "GET" && /^\/api\/library\/loudness\/[^/]+$/.test(path)) {
    return send(200, { track_id: decodeURIComponent(path.split("/")[5]), lufs: null, cached_count: 0 });
  }
  if (req.method === "GET" && path === "/api/export") return send(200, { ok: true, note: "mock : export non simulé" });
  if (req.method === "GET" && /^\/api\/playlists\/[^/]+$/.test(path)) {
    const id = decodeURIComponent(path.split("/")[3]);
    const p = mockPlaylists.find((x) => x.id === id);
    if (!p) return send(404, { error: `playlist inconnue: ${id}` });
    // #1110: a smart playlist finds every song, in reverse, and holds none of its own
    const songs = p.rules ? [...tracks].reverse() : p.track_ids.map((tid) => tracks.find((x) => x.id === tid)).filter(Boolean);
    return send(200, { playlist: p, tracks: songs });
  }
  if (req.method === "POST" && path === "/api/playlists") {
    const p = { id: `pl${mockPlaylists.length + 1}`, name: data.name, track_ids: data.track_ids ?? [], created_at: 1, rules: data.rules ?? null };
    mockPlaylists.push(p);
    return send(200, p);
  }
  if (req.method === "PATCH" && /^\/api\/playlists\/[^/]+$/.test(path)) {
    const p = mockPlaylists.find((x) => x.id === decodeURIComponent(path.split("/")[3]));
    if (!p) return send(404, { error: "playlist introuvable" });
    return send(200, Object.assign(p, data));
  }
  if (req.method === "GET" && /^\/api\/packs\/locale\/[^/]+$/.test(path)) return send(200, {});
  if (req.method === "GET" && /^\/api\/packs\/theme-asset\/[^/]+$/.test(path)) return send(404, { error: "asset de thème inconnu (mock)" });
  if (req.method === "GET" && /^\/api\/public\/shares\/[^/]+$/.test(path)) return send(404, { error: "partage inconnu (mock)" });
  if (req.method === "DELETE" && /^\/api\/sources\/[^/]+$/.test(path)) {
    const id = decodeURIComponent(path.split("/")[3]);
    mockSources = mockSources.filter((x) => x.id !== id);
    mockOauth.delete(id);
    broadcast();
    return send(200, mockSources);
  }
  if (req.method === "POST" && (path === "/api/queue/add" || path === "/api/queue/add-next")) {
    const t = { ...tracks[0], id: `q-${state.queue.length}-${Date.now()}`, title: data?.title ?? data?.uri ?? "Ajout", uri: data?.uri ?? `auris://local/q-${state.queue.length}`, duration_secs: 200 };
    if (path === "/api/queue/add-next" && state.queue_index != null) state.queue.splice(state.queue_index + 1, 0, t);
    else state.queue.push(t);
    broadcast();
    return send(200, state);
  }
  if (req.method === "POST" && path === "/api/library/loudness/scan") return send(200, { ok: true, started: true, total: tracks.length });
  if (req.method === "POST" && path === "/api/favorites/toggle") return send(200, { kind: data?.kind ?? "track", id: data?.id ?? "", pinned: true });
  if (req.method === "POST" && path === "/api/radios/artist-radio") return send(200, { artist: data?.name ?? "", tag: "rock", count: 1, state });
  if (req.method === "POST" && /^\/api\/radios\/[^/]+\/play$/.test(path)) return send(200, goLive());
  if (req.method === "DELETE" && /^\/api\/radios\/[^/]+$/.test(path)) return send(200, { ok: true });
  if (req.method === "POST" && path === "/api/podcasts/subscribe") {
    return send(200, { id: `pod-${mockShares.length}-${Date.now()}`, title: data?.title ?? "Podcast Test", author: "Auteur Test", feed_url: data?.feed_url ?? "http://podcast.test/feed.xml", artwork: "", description: "", subscribed: true });
  }
  if (req.method === "DELETE" && /^\/api\/podcasts\/subscriptions\/[^/]+$/.test(path)) return send(200, { ok: true });
  if (req.method === "POST" && path === "/api/podcasts/play") return send(200, state);
  if (req.method === "POST" && (path === "/api/ripcd/info" || path === "/api/ripcd/rip" || path === "/api/ripcd/stop")) return send(200, RIP_IDLE);
  if (req.method === "POST" && path === "/api/ripcd/eject") return send(200, { ok: true, stderr: "" });
  if (req.method === "POST" && (path === "/api/spotify/start" || path === "/api/spotify/stop")) return send(200, SPOT_IDLE);
  if (req.method === "POST" && path === "/api/spotify/event") return send(200, { ok: true });
  if (req.method === "POST" && (path === "/api/bluetooth/scan" || path === "/api/bluetooth/pair" || path === "/api/bluetooth/connect" || path === "/api/bluetooth/disconnect" || path === "/api/bluetooth/trust" || path === "/api/bluetooth/remove")) return send(200, btState);
  if (req.method === "POST" && path === "/api/bluetooth/output") { if (data?.mac) state.audio_device = `bluez_output.${String(data.mac).replaceAll(":", "_")}.a2dp_sink`; broadcast(); return send(200, state); }
  if (req.method === "POST" && /^\/api\/themes\/[^/]+\/install-from-catalog$/.test(path)) {
    const id = decodeURIComponent(path.split("/")[3]);
    const t = THEMES_MOCK.themes.find((x) => x.id === id);
    if (!t) return send(404, { error: `thème inconnu: ${id}` });
    return send(200, { pack: { id: t.id, name: t.name, version: t.version, kind: "theme" }, activated: true });
  }
  if (req.method === "POST" && path === "/api/transfer/copy") return send(200, { files: 0, bytes: 0, dirs: 0, errors: [] });
  if (req.method === "POST" && path === "/api/audio/device") { state.audio_device = data?.device ?? null; broadcast(); return send(200, state); }
  if (req.method === "POST" && path === "/api/audio/exclusive") return send(200, { ok: true, enabled: !!data?.enabled });
  if (req.method === "POST" && path === "/api/audio/dop-setup") return send(200, { ok: true });
  if (req.method === "POST" && path === "/api/audio/restart-audio") return send(200, { ok: true });
  if (req.method === "POST" && (path === "/api/system/reset" || path === "/api/system/reboot" || path === "/api/system/shutdown")) return send(200, { ok: true, message: "mock : action simulée" });
  if (req.method === "POST" && path === "/api/settings/restore") return send(200, settings);
  if (req.method === "POST" && path === "/api/settings/backup/webdav") return send(200, { ok: true, files: 0, bytes: 0, detail: "mock" });
  if (req.method === "POST" && path === "/api/settings/restore/webdav") return send(200, { ok: true, restored: [], detail: "mock" });
  if (req.method === "POST" && path === "/api/lastfm/test") return send(200, { ok: false, name: null, playcount: null, url: null });
  if (req.method === "POST" && path === "/api/lastfm/token") return send(200, { token: "mock-token", auth_url: "https://www.last.fm/api/auth/?api_key=mock&token=mock-token" });
  if (req.method === "POST" && path === "/api/lastfm/session") return send(200, { session_key: "mock-session", name: "testeur" });
  if (req.method === "POST" && path === "/api/listenbrainz/test") return send(200, { ok: false, user: null });
  if (req.method === "POST" && path === "/api/discord/test") return send(200, { ok: false, detail: null });
  if (req.method === "POST" && /^\/api\/plugins\/[^/]+\/install-from-catalog$/.test(path)) {
    const id = decodeURIComponent(path.split("/")[3]);
    const p = CATALOG_MOCK.plugins.find((x) => x.id === id);
    if (!p) return send(404, { error: `plugin inconnu: ${id}` });
    const info = { ...p, dir: `/data/auris/plugins/${id}`, enabled: true, offset_ms: 0, rtt_ms: 0, age_ms: 0 };
    installedPlugins = installedPlugins.filter((x) => x.id !== id).concat([info]);
    broadcast();
    return send(200, info);
  }
  if (req.method === "POST" && /^\/api\/plugins\/[^/]+\/(enable|disable)$/.test(path)) {
    const [, id, action] = path.match(/^\/api\/plugins\/([^/]+)\/(enable|disable)$/);
    const p = installedPlugins.find((x) => x.id === decodeURIComponent(id));
    if (!p) return send(404, { error: `plugin non installé: ${id}` });
    p.enabled = action === "enable";
    broadcast();
    return send(200, p);
  }
  if (req.method === "POST" && /^\/api\/plugins\/[^/]+\/test$/.test(path)) return send(200, { ok: true, detail: "mock", rtt_ms: 1 });
  if (req.method === "POST" && /^\/api\/plugins\/[^/]+\/call$/.test(path)) return send(200, { ok: true, result: null });
  if (req.method === "DELETE" && /^\/api\/plugins\/[^/]+$/.test(path)) {
    installedPlugins = installedPlugins.filter((x) => x.id !== decodeURIComponent(path.split("/")[3]));
    broadcast();
    return send(200, { ok: true });
  }
  if (req.method === "POST" && path === "/api/multiroom/groups") {
    const g = { id: `g${mrState.groups.length + 1}`, name: data?.name ?? "Groupe", members: data?.members ?? [] };
    mrState.groups.push(g);
    return send(200, g);
  }
  if (req.method === "DELETE" && /^\/api\/multiroom\/groups\/[^/]+$/.test(path)) {
    mrState.groups = mrState.groups.filter((g) => g.id !== decodeURIComponent(path.split("/")[4]));
    return send(200, { ok: true });
  }
  if (req.method === "POST" && /^\/api\/multiroom\/groups\/[^/]+\/members$/.test(path)) return send(200, { ok: true });
  if (req.method === "POST" && /^\/api\/multiroom\/(play|pause|stop|seek|volume|receive)$/.test(path)) {
    const action = path.split("/").pop();
    if (action === "pause") state.status = "paused";
    if (action === "play") { if (state.current) state.status = "playing"; }
    if (action === "stop") { state.status = "stopped"; }
    if (action === "seek" && typeof data?.secs === "number") state.position_secs = data.secs;
    if (action === "volume" && typeof data?.volume === "number") state.volume = data.volume;
    broadcast();
    return send(200, { group: data?.group ?? "all", action, ok: [mrState.self_id], failed: [] });
  }
  if (req.method === "POST" && path === "/api/player/output") {
    state.output_mode = data?.mode === "browser" || data?.mode === "cast" ? data.mode : "local";
    mockTarget = state.output_mode === "browser" ? (data?.client ?? null) : null;
    broadcast();
    return send(200, state);
  }
  if (req.method === "DELETE" && /^\/api\/shares\/[^/]+$/.test(path)) {
    mockShares = mockShares.filter((s) => s.token !== decodeURIComponent(path.split("/")[3]));
    return send(200, { ok: true });
  }
  return send(404, { error: `mock: ${req.method} ${path} inconnu` });
}

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".ico": "image/x-icon",
  ".json": "application/json",
  ".webmanifest": "application/manifest+json",
  ".woff2": "font/woff2",
};

async function serveStatic(res, url) {
  let p = normalize(decodeURIComponent(url.pathname)).replace(/^([/\\])+/, "");
  if (p === "" || p.endsWith("/")) p += "index.html";
  const file = join(DIST, p);
  if (!file.startsWith(DIST)) { res.writeHead(403); return res.end(); }
  try {
    const content = await readFile(file);
    res.writeHead(200, { "content-type": MIME[extname(file)] ?? "application/octet-stream" });
    res.end(content);
  } catch {
    // SPA : repli sur index.html
    try {
      const content = await readFile(join(DIST, "index.html"));
      res.writeHead(200, { "content-type": MIME[".html"] });
      res.end(content);
    } catch {
      res.writeHead(404);
      res.end("dist/ introuvable — lancer `npm run build` d'abord");
    }
  }
}

const server = createServer(async (req, res) => {
  const url = new URL(req.url, `http://${req.headers.host ?? "localhost"}`);
  try {
    if (Date.now() < cutUntil && !url.pathname.startsWith("/api/__test/")) return req.socket.destroy(); // #1131
    if (url.pathname.startsWith("/api/")) return await handleApi(req, res, url);
    return await serveStatic(res, url);
  } catch (e) {
    res.writeHead(500, { "content-type": "application/json" });
    res.end(JSON.stringify({ error: String(e) }));
  }
});

const wss = new WebSocketServer({ server, path: "/ws", verifyClient: () => Date.now() >= cutUntil });
// #1023: a client that says which queue it holds gets the queue only when it is another one.
let queueRev = 1;
let queueSeen = "";
function lightState(held) {
  const seen = JSON.stringify(state.queue);
  if (seen !== queueSeen) { queueSeen = seen; queueRev += 1; }
  const { queue, ...rest } = state;
  return { ...rest, queue_rev: queueRev, ...(held === queueRev ? {} : { queue }) };
}
function push(client) {
  const payload = client.held === null ? state : lightState(client.held);
  if (client.held !== null) client.held = payload.queue_rev;
  client.send(JSON.stringify({ type: "state", payload }));
}
function broadcast() {
  for (const client of wss.clients) if (client.readyState === 1) push(client);
}
wss.on("connection", (ws, req) => {
  const held = new URL(req.url, "http://localhost").searchParams.get("queue_rev");
  ws.held = held === null ? null : Number(held);
  push(ws);
});

server.listen(PORT, "127.0.0.1", () => {
  console.log(`mock auris sur http://127.0.0.1:${PORT} (dist: ${DIST})`);
});
