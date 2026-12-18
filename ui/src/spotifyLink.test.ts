// #582: a Spotify link typed in the search bar is resolved, not searched.

import { describe, expect, it } from "vitest";
import { isSpotifyLink, spotifyTitle } from "./spotifyLink";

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
