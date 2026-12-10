// Dedicated search page (#429, façon Nova) : grand champ + bouton « dé »
// (requête aléatoire) + chips de sources. Rendu via react-dom/server
// (markup statique) — les résultats, eux, sont chargés en effet.

import { renderToStaticMarkup } from "react-dom/server";

import { describe, expect, it } from "vitest";

import type { Source } from "../api";

import { SearchView } from "./Search";

const sources: Source[] = [
  { id: "local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "nas", name: "NAS — FLAC", enabled: true, kind: "smb" },
  { id: "off", name: "Désactivée", enabled: false, kind: "usb" },
];

function renderSearch(): string {
  // apostrophes échappées en &#x27; par react-dom/server : on décode.
  return renderToStaticMarkup(
    <SearchView sources={sources} q0="" nonce={0}
      playTrack={() => {}} playAll={() => {}} playUri={() => {}} act={async (fn) => { await fn().catch(() => {}); }} say={() => {}}
      openAlbum={() => {}} openArtist={() => {}} openSource={() => {}}
      favs={{ tracks: [], albums: [], artists: [] }} onToggleFav={() => {}}
      pins={{ albums: [], playlists: [], radios: [] }} onTogglePin={() => {}} />
  ).replace(/&#x27;/g, "'");
}

describe("SearchView (#429 page Recherche dédiée)", () => {
  it("rend le champ XL avec son aria-label et le bouton dé", () => {
    const html = renderSearch();
    expect(html).toContain('class="search-hero"');
    expect(html).toMatch(/<input[^>]*aria-label="Rechercher"/);
    expect(html).toMatch(/<button[^>]*title="Recherche aléatoire"/);
  });

  it("rend les chips de sources : « Toutes les sources » + actives seulement", () => {
    const html = renderSearch();
    expect(html).toContain("Toutes les sources");
    expect(html).toContain("Ma musique (PC)");
    expect(html).toContain("NAS — FLAC");
    expect(html).not.toContain("Désactivée");
    // 1 chip « toutes » + 2 sources actives
    expect((html.match(/chip-btn/g) || []).length).toBe(3);
  });
});
