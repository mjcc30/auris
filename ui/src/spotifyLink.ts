// #582: a Spotify link in the search bar is resolved by the server, not searched.

import { t } from "./i18n";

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

export const spotifyTitle = (kind: SpotifyKind, name: string) =>
  t("Spotify · {kind} {name}", { kind: t(KIND[kind]), name });

/** #852 : ligne de méta de l'en-tête (artiste · année · N titres), sans les parties inconnues. */
export const spotifyHeaderMeta = (
  h: { subtitle?: string | null; year?: number | null },
  count: number,
): string =>
  [h.subtitle, h.year, count > 0 ? t("{count} titres", { count }) : null]
    .filter((x) => x !== null && x !== undefined && x !== "")
    .join(" · ");
