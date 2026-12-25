// System types (version, update, yt-dlp, system/network settings, storage). Split out of api.ts, which re-exports them.

export interface SystemInfo {
  name: string;
  version: string;
  /** Tampon de build (#192) : `git describe --tags --always --dirty` à la compilation. */
  git: string;
  /** Date de compilation du binaire, ex. « 2026-11-30 21:05 UTC ». */
  build_time: string;
  os: string;
  arch: string;
  uptime_secs: number;
  track_count: number;
  source_count: number;
  audio_device: string | null;
}

export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string | null;
  checked_at: number;
  /** Canal de mise à jour actif : « stable » (tags v*) ou « nightly » (#201). */
  channel?: string;
  /** Message d'erreur de la dernière vérification, si elle a échoué (#309). */
  error?: string | null;
  /** Notes de version (changelog) de la dernière release, si publiées (#380). */
  notes?: string | null;
  /** Date de publication de la dernière release, ISO 8601 (#496) — en-tête du
   *  « Journal des modifications » de l'avis de mise à jour. */
  published_at?: string | null;
}

/** Réponse de POST /api/system/update (#199). */
export interface UpdateInstallResult {
  updated: boolean;
  info?: UpdateInfo;
  restart_required?: boolean;
  error?: string;
}

/** Statut du binaire yt-dlp (#200) — GET /api/ytdlp/status. */
export interface YtdlpStatus {
  installed: boolean;
  version: string | null;
  /** Chemin effectivement utilisé. */
  path: string;
  /** Origine : "env" (AURIS_YTDLP), "data" (<data_dir>/bin) ou "path" (PATH). */
  source: "env" | "data" | "path";
  /** Chemin géré par Auris, là où le téléchargement écrira le binaire. */
  managed_path: string;
}

/** Réponse de POST /api/ytdlp/install (#200). */
export interface YtdlpInstallResult {
  installed: boolean;
  version?: string | null;
  path?: string;
  asset?: string;
  release?: string;
  error?: string;
}

export interface SystemSettings {
  device_name: string;
  timezone: string | null;
  /** Token d'accès (#97) — masqué ("********") quand il est défini. */
  access_token: string | null;
  /** HTTPS is terminated by a reverse proxy: the login cookie is always `Secure` (#850). */
  behind_tls_proxy?: boolean;
}

export interface NetworkSettings {
  hostname: string | null;
  dlna_renderer: boolean;
  /** Subsonic API (`/rest`) for third-party apps (#1087). */
  subsonic_server: boolean;
  /** MPD server, on the port `mpd_port` of config.toml (#1087). */
  mpd_server: boolean;
}

/** Interface réseau système (#44). */
export interface NetInterface {
  name: string;
  mac: string | null;
  up: boolean;
  loopback: boolean;
  wifi: boolean;
  ips: string[];
  default_route: boolean;
  rx_bytes: number;
  tx_bytes: number;
}

export interface StorageInfo {
  data_dir: string;
  used_bytes: number;
  total_bytes: number;
  free_bytes: number;
}
