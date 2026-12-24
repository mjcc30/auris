// Types du lecteur et de la navigation (PlayerState, Track, AudioFormat,
// BrowseEntry…) — extraits de api.ts (#833), qui les ré-exporte : les sites
// d'import existants ne changent pas.

/** Format audio sérialisé par le backend (`#[serde(tag = "kind")]`, auris-core).
 * Variantes courantes : « pcm » (sample_rate/bits/channels, codec optionnel),
 * « dsd », et « codec » (#833) — `{ kind: "codec", codec: "mp3" }`, codec connu
 * sans ouvrir le flux (extrait Deezer, fichier archive.org par extension).
 * D'anciens index portent des kinds libres (« flac », « mp3 », « dsf »). */
export type AudioFormat = { kind: string; sample_rate?: number; bits?: number; channels?: number; codec?: string };

export interface Track {
  id: string;
  title: string;
  artist: string;
  album: string;
  album_artist: string;
  duration_secs: number | null;
  track_number: number | null;
  disc_number: number | null;
  year: number | null;
  genre: string | null;
  uri: string;
  source_id: string;
  format: AudioFormat | null;
  size_bytes: number | null;
  has_cover: boolean;
  /** Crédits étendus lus au scan (#73). */
  composer?: string | null;
  producer?: string | null;
  label?: string | null;
  publisher?: string | null;
  isrc?: string | null;
  copyright?: string | null;
  /** Paroles embarquées — uniquement sur la route individuelle, absentes de la liste. */
  lyrics?: string | null;
  /** Piste détectée comme générée par IA (#122) — absent si non détectée. */
  ai_flag?: boolean | null;
  /** Page of the track on its streaming service (#714). */
  external_url?: string | null;
  /** Remote cover art carried by the track itself (#870): read from the
   * public open.spotify.com embed page for `spotify:` tracks. */
  cover_url?: string | null;
}

/** Piste de l'historique d'écoute (#69) : Track + `last_played` (timestamp Unix). */
export type HistoryTrack = Track & { last_played: number };

export interface PlayerState {
  status: "stopped" | "playing" | "paused";
  current: Track | null;
  position_secs: number;
  duration_secs: number;
  volume: number;
  muted: boolean;
  repeat: "off" | "all" | "one";
  shuffle: boolean;
  queue: Track[];
  queue_index: number | null;
  audio_device: string | null;
  current_format: AudioFormat | null;
  max_volume: number;
  volume_mode: string;
  output_mode: "local" | "browser" | "cast";
  /** Backend de sortie actif, ex. « cpal » ou « exclusif 176400 Hz, 24 bits PCM, 2 ch ». */
  output_backend: string;
  /** Flux live (webradio) : durée inconnue, lecture infinie, seek inopérant. */
  is_live: boolean;
  /** Morceau en cours sur un flux live (métadonnées ICY StreamTitle). */
  stream_title: string | null;
  /** Artist and title the server parsed from `stream_title` (#672); absent when
   * the station sends no `Artist - Title` pair. */
  stream_track?: StreamTrack | null;
  /** Copie réellement jouée d'un titre `spotify:` (#833) — absente pour toute
   * autre piste (la source est alors `current.source_id`). */
  resolved?: ResolvedSource | null;
}

/** The state as the server sends it to this page (#1023): `queue` is left out when
 * it is the one the page said it holds, named by `queue_rev`. A server older than
 * that sends the whole state, without `queue_rev`. */
export type ServerState = Omit<PlayerState, "queue"> & { queue?: Track[]; queue_rev?: number };

/** Track announced by a live stream (#672). */
export interface StreamTrack { artist: string; title: string }

/** Origine de la copie jouée d'un titre Spotify (#833). */
export type ResolvedOrigin = "search" | "chosen";

/** Copie réellement jouée pour un titre `spotify:` (#833) : d'où vient le flux.
 * Lecture de la mémoire de matching, jamais une nouvelle recherche réseau. */
export interface ResolvedSource {
  /** URI de la copie jouée, ex. `src://archive/file/…/….mp3`. */
  uri: string;
  source_id: string;
  source_name: string;
  /** « search » : trouvée par la recherche automatique ; « chosen » : choisie
   * par l'utilisateur parmi les candidates (#832). */
  origin: ResolvedOrigin;
}

/** Devices with an open UI and the "Play here" target (#668). */
export interface LiveClients {
  clients: { id: string; name: string }[];
  target: string | null;
}

export interface BrowseEntry {
  name: string;
  uri: string;
  is_dir: boolean;
  size: number | null;
  format: AudioFormat | null;
  is_audio: boolean;
  /** Tags connus par la source sans ouvrir le fichier (catalogues cloud :
   * Deezer, archive.org) — miroirs de `EntryMeta` côté Rust (#833). */
  meta?: EntryMeta | null;
}

/** Tags d'une piste portés par une entrée de navigation (#833). */
export interface EntryMeta {
  title: string;
  artist: string;
  album: string;
  duration_secs: number | null;
  track_number: number | null;
  year: number | null;
  /** Page de la piste sur le site de la source. */
  external_url: string | null;
}
