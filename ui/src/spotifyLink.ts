// #582: a Spotify link in the search bar is resolved by the server, not searched.

import { fmtTime, type Track } from "./api";
import { t } from "./i18n";
import { fmtPlaytime } from "./player";
import { cl } from "./text";

const LINK = /^(https?:\/\/)?open\.spotify\.com\/|^spotify:/i;

export type SpotifyKind = "track" | "album" | "playlist" | "artist";

export const isSpotifyLink = (q: string) => LINK.test(q.trim());

// #832 : URI d'un titre Spotify (file d'attente) — c'est sur ces lignes que le
// menu « Choisir une autre vidéo » se propose. Mêmes préfixes que le backend
// (spotify_link::parse_link : intl-XX et embed optionnels).
const TRACK_URI = /^(spotify:track:|https?:\/\/open\.spotify\.com\/(intl-[a-z-]+\/)?(embed\/)?track\/)/i;

export const isSpotifyTrackUri = (uri: string | null | undefined): boolean =>
  !!uri && TRACK_URI.test(uri.trim());

const KIND: Record<SpotifyKind, string> = {
  track: "titre",
  album: "album",
  playlist: "liste de lecture",
  artist: "artiste",
};

/// The type shown above the name in the album view (#852).
export const spotifyKind = (kind: SpotifyKind) => t("Spotify · {kind}", { kind: t(KIND[kind]) });

/// What POST /api/spotify/resolve answers, as the album view reads it.
export interface SpotifyEntity {
  kind: SpotifyKind;
  name: string;
  tracks: Track[];
  cover_url?: string | null;
  artist?: string | null;
  year?: number | null;
}

/// Line under the name (#852): artist, year, track count, length. An album
/// the answer names no artist for shows its first track's. Past one hour the
/// length reads h:mm:ss (a 150-track playlist, not "610:30").
export function spotifyHeaderLine(e: Omit<SpotifyEntity, "name">): string {
  const artist = e.artist || (e.kind === "album" ? e.tracks[0]?.artist : "");
  const secs = e.tracks.reduce((sum, x) => sum + (x.duration_secs || 0), 0);
  const length = secs >= 3600 ? fmtPlaytime(secs) : secs > 0 ? fmtTime(secs) : "";
  return [artist, e.year, cl(e.tracks.length, "titre", "titres"), length]
    .filter(Boolean)
    .join(" · ");
}
