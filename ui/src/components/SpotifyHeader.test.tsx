// Header of a resolved Spotify link (#852): cover, type, name, then artist,
// year, track count and length, like the album view of Spotify.
// Rendered with react-dom/server (static markup), as NowPlayingPanel.test.tsx.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { Track } from "../api";

import { SpotifyHeader } from "./SpotifyHeader";

const track = { artist: "Drake", duration_secs: 200 } as Track;

describe("SpotifyHeader (#852)", () => {
  it("shows the cover, the type, the name and the details line", () => {
    const html = renderToStaticMarkup(
      <SpotifyHeader res={{ kind: "album", name: "Scorpion", cover_url: "https://i.scdn.co/image/a640", artist: "Drake", year: 2018, tracks: [track] }} />,
    );
    expect(html).toContain('src="https://i.scdn.co/image/a640"');
    expect(html).toContain("Spotify · album");
    expect(html).toContain("<h1");
    expect(html).toContain("Scorpion");
    expect(html).toContain("Drake · 2018 · 1 titre · 3:20");
  });
  it("shows an icon when Spotify gives no cover", () => {
    const html = renderToStaticMarkup(<SpotifyHeader res={{ kind: "playlist", name: "Mix", tracks: [] }} />);
    expect(html).not.toContain("<img");
    expect(html).toContain("<svg");
  });
});
