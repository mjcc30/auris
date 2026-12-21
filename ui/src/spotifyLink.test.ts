// #582: a Spotify link typed in the search bar is resolved, not searched.

import { describe, expect, it } from "vitest";
import type { Track } from "./api";
import { isSpotifyLink, isSpotifyTrackUri, spotifyHeaderLine, spotifyKind } from "./spotifyLink";

describe("isSpotifyLink", () => {
  it("accepts web and URI links, with spaces around", () => {
    expect(isSpotifyLink("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=x")).toBe(true);
    expect(isSpotifyLink("  open.spotify.com/intl-fr/album/4cOdK2wGLETKBW3PvgPWqT ")).toBe(true);
    expect(isSpotifyLink("spotify:playlist:4cOdK2wGLETKBW3PvgPWqT")).toBe(true);
  });
  it("refuses plain text and other hosts", () => {
    expect(isSpotifyLink("daft punk")).toBe(false);
    expect(isSpotifyLink("https://example.com/open.spotify.com/track/x")).toBe(false);
    expect(isSpotifyLink("my spotify: mix")).toBe(false);
  });
});

describe("spotifyKind (#852)", () => {
  it("labels the type above the name of the album view", () => {
    expect(spotifyKind("album")).toBe("Spotify · album");
    expect(spotifyKind("playlist")).toBe("Spotify · liste de lecture");
  });
});

const track = (artist: string, duration_secs: number) => ({ artist, duration_secs }) as Track;

describe("spotifyHeaderLine (#852)", () => {
  it("names the artist, the year, the track count and the length", () => {
    const tracks = [track("Drake", 200), track("Drake", 125)];
    expect(spotifyHeaderLine({ kind: "album", artist: "Drake", year: 2018, tracks })).toBe("Drake · 2018 · 2 titres · 5:25");
  });
  it("falls back on the first track's artist for an album only", () => {
    const tracks = [track("Rick Astley", 60)];
    expect(spotifyHeaderLine({ kind: "album", tracks })).toBe("Rick Astley · 1 titre · 1:00");
    // a playlist mixes artists: none is put forward
    expect(spotifyHeaderLine({ kind: "playlist", artist: null, tracks })).toBe("1 titre · 1:00");
  });
  it("counts hours past one hour, not 610 minutes", () => {
    const tracks = [track("A", 36000), track("B", 630)];
    expect(spotifyHeaderLine({ kind: "playlist", artist: "Spotify", tracks })).toBe("Spotify · 2 titres · 10:10:30");
  });
  it("leaves out an unknown length", () => {
    expect(spotifyHeaderLine({ kind: "playlist", artist: "Spotify", tracks: [] })).toBe("Spotify · 0 titres");
  });
});

describe("isSpotifyTrackUri (#832)", () => {
  it("accepts track URIs and track web links, with intl/embed prefixes", () => {
    expect(isSpotifyTrackUri("spotify:track:4cOdK2wGLETKBW3PvgPWqT")).toBe(true);
    expect(isSpotifyTrackUri("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=x")).toBe(true);
    expect(isSpotifyTrackUri("https://open.spotify.com/intl-fr/track/13OKTzz014LoWpLLsP8AH5")).toBe(true);
    expect(isSpotifyTrackUri("  spotify:track:4cOdK2wGLETKBW3PvgPWqT ")).toBe(true);
  });
  it("refuses other Spotify kinds, local URIs and empty values", () => {
    expect(isSpotifyTrackUri("spotify:album:1ATL5GLyefJaxhQzSPVrLX")).toBe(false);
    expect(isSpotifyTrackUri("spotify:playlist:37i9dQZF1DWUOz2BqXwdkF")).toBe(false);
    expect(isSpotifyTrackUri("https://open.spotify.com/artist/1Xyo4u8uXC1ZmMpatF05PJ")).toBe(false);
    expect(isSpotifyTrackUri("auris://local/t1")).toBe(false);
    expect(isSpotifyTrackUri("https://example.com/track/x")).toBe(false);
    expect(isSpotifyTrackUri("")).toBe(false);
    expect(isSpotifyTrackUri(null)).toBe(false);
    expect(isSpotifyTrackUri(undefined)).toBe(false);
  });
});
