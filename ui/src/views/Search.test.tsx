// Page Recherche v2 (#477) : barre compacte (le titre est dans la topbar, plus
// de h1 redondant), bouton « dé », chips de sources. Sans résultats chargés,
// pas de chips de catégories ni de compteur. Rendu via react-dom/server.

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

describe("SearchView (#477 page Recherche v2)", () => {
  it("rend la barre compacte : pas de h1, pas d'icône en tête, placeholder court, bouton dé + bouton recherche icône seule", () => {
    const html = renderSearch();
    expect(html).not.toMatch(/<h1/);
    // le champ est le premier élément de la barre (plus d'icône loupe à gauche)
    expect(html).toContain('class="search-hero"><input');
    expect(html).toMatch(/<input[^>]*aria-label="Rechercher"/);
    expect(html).toContain('placeholder="Titre, album, artiste, radio…"');
    expect(html).toMatch(/<button[^>]*title="Recherche aléatoire"/);
    // le bouton « Rechercher » est icône seule (loupe), avec aria-label pour l'a11y
    expect(html).toMatch(/<button[^>]*aria-label="Rechercher"[^>]*><svg/);
  });

  it("rend les chips de sources (« Toutes les sources » + actives seulement), sans chips de catégories ni compteur sans résultats", () => {
    const html = renderSearch();
    expect(html).toContain("Toutes les sources");
    expect(html).toContain("Ma musique (PC)");
    expect(html).toContain("NAS — FLAC");
    expect(html).not.toContain("Désactivée");
    // 1 chip « toutes » + 2 sources actives
    expect((html.match(/chip-btn/g) || []).length).toBe(3);
    expect(html).not.toContain("cat-chips");
    expect(html).not.toContain("result-count");
  });
});
