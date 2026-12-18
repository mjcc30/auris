// #582: a Spotify link in the search bar is resolved by the server, not searched.

import { t } from "./i18n";

const LINK = /^(https?:\/\/)?open\.spotify\.com\/|^spotify:/i;

export type SpotifyKind = "track" | "album" | "playlist" | "artist";

export const isSpotifyLink = (q: string) => LINK.test(q.trim());

const KIND: Record<SpotifyKind, string> = {
  track: "titre",
  album: "album",
  playlist: "liste de lecture",
  artist: "artiste",
};

export const spotifyTitle = (kind: SpotifyKind, name: string) =>
  t("Spotify · {kind} {name}", { kind: t(KIND[kind]), name });
