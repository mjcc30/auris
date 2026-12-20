// Types du lecteur et de la navigation (PlayerState, Track, AudioFormat,
// BrowseEntry…) — extraits de api.ts (#833), qui les ré-exporte : les sites
// d'import existants ne changent pas.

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
}
