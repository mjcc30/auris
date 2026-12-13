import { readFileSync } from "node:fs";

import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

// #507 — survol des cartes rondes (artistes, Accueil) aligné sur Bibliothèque
// (.artist-card) : liseré doré (--accent) sur le rond, sans fond ni zoom.
// Le comportement réel au survol est couvert par e2e/home.spec.ts (#507).

const css = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");

describe("survol des cartes rondes #507", () => {

  it(".card.round .cover a une bordure au repos (base du liseré)", () => {

    const m = css.match(/\.card\.round \.cover \{([^}]*)\}/s);
    expect(m, ".card.round .cover introuvable").not.toBeNull();
    expect(m![1]).toMatch(/border:\s*1px solid var\(--border\)/s);
  });

  it("au survol (et focus-within), le rond passe en --accent comme .artist-card:hover .artist-cover", () => {

    expect(css).toMatch(/\.card\.round:hover \.cover, \.card\.round:focus-within \.cover \{[^}]*border-color:\s*var\(--accent\)/s);
    // référence Bibliothèque
    expect(css).toMatch(/\.artist-card:hover \.artist-cover \{[^}]*border-color:\s*var\(--accent\)/s);
  });

  it("le survol d'une carte ronde n'a pas de fond (comme .artist-card)", () => {

    expect(css).toMatch(/\.card\.round:hover \{[^}]*background:\s*transparent/s);
  });

  it("le sous-titre des cartes rondes accueille le cœur favori en ligne (flex)", () => {

    expect(css).toMatch(/\.card\.round \.s \{[^}]*display:\s*inline-flex/s);
  });

  it("plus de zoom de l'image sur les cartes rondes (zoom réservé aux pochettes carrées)", () => {

    expect(css).toMatch(/\.card:not\(\.src-tile\):not\(\.round\):hover \.cover img \{[^}]*transform:\s*scale\(1\.05\)/s);
    expect(css).not.toMatch(/\.card:not\(\.src-tile\):hover \.cover img/);
  });
});
