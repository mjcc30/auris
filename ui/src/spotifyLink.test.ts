// #582: a Spotify link typed in the search bar is resolved, not searched.

import { describe, expect, it } from "vitest";
import { isSpotifyLink, isSpotifyTrackUri, spotifyHeaderMeta, spotifyTitle } from "./spotifyLink";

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

describe("spotifyTitle", () => {
  it("names the type and the entity", () => {
    expect(spotifyTitle("album", "Discovery")).toBe("Spotify · album Discovery");
    expect(spotifyTitle("playlist", "Mix")).toBe("Spotify · liste de lecture Mix");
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

describe("spotifyHeaderMeta (#852)", () => {
  it("joins artist, year and track count, skipping what is unknown", () => {
    expect(spotifyHeaderMeta({ subtitle: "Drake", year: 2018 }, 25)).toBe("Drake · 2018 · 25 titres");
    expect(spotifyHeaderMeta({ subtitle: "Spotify" }, 96)).toBe("Spotify · 96 titres");
    expect(spotifyHeaderMeta({}, 10)).toBe("10 titres");
    expect(spotifyHeaderMeta({ subtitle: "Drake", year: null }, 0)).toBe("Drake");
  });
});
