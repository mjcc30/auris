import { readFileSync } from "node:fs";

import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

// #440 — <880px le panneau « Lecture en cours » devient une bottom sheet
// pleine largeur (position: fixed, bottom: 0, coins arrondis, handle de
// fermeture + backdrop) au lieu d'un tiroir droit qui laisse voir la liste.
// Les comportements (géométrie réelle au viewport) sont couverts par
// e2e/np-sheet.spec.ts.

const css = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");

// Extrait le bloc @media (max-width: 880px) (accolade fermante en colonne 0).
const m = css.match(/@media \(max-width: 880px\) \{([\s\S]*?)\n\}/);
const media = m ? m[1] : "";

describe("bottom sheet du panneau Lecture en cours #440", () => {

  it("le bloc @media (max-width: 880px) existe", () => {

    expect(m, "bloc @media (max-width: 880px) introuvable dans styles.css").not.toBeNull();
  });

  it("desktop : .np-backdrop et .np-handle sont masqués hors media query", () => {

    const base = css.replace(/@media[^{]*\{[\s\S]*?\n\}/g, "");
    expect(base).toMatch(/\.np-backdrop \{[^}]*display:\s*none/s);
    expect(base).toMatch(/\.np-handle \{[^}]*display:\s*none/s);
  });

  it("<880px : .np-panel devient fixed pleine largeur, ancrée en bas, coins arrondis", () => {

    const panel = media.match(/\.np-panel \{([^}]*)\}/s);
    expect(panel, ".np-panel absent du bloc media").not.toBeNull();
    const rule = panel![1];
    expect(rule).toMatch(/position:\s*fixed/s);
    expect(rule).toMatch(/left:\s*0/s);
    expect(rule).toMatch(/right:\s*0/s);
    expect(rule).toMatch(/bottom:\s*0/s);
    expect(rule).toMatch(/width:\s*auto/s);
    expect(rule).toMatch(/border-left:\s*none/s);
    expect(rule).toMatch(/border-top:\s*1px solid var\(--border\)/s);
    expect(rule).toMatch(/border-radius:\s*18px 18px 0 0/s);
    expect(rule).toMatch(/box-shadow:\s*var\(--shadow-modal\)/s);
    expect(rule).toMatch(/z-index:\s*7[01]/s);
    // hauteur bornée : la sheet ne couvre pas tout l'écran
    expect(rule).toMatch(/max-height:\s*86vh/s);
  });

  it("<880px : .np-backdrop plein écran au-dessus du contenu, sous la sheet", () => {

    const bd = media.match(/\.np-backdrop \{([^}]*)\}/s);
    expect(bd, ".np-backdrop absent du bloc media").not.toBeNull();
    const rule = bd![1];
    expect(rule).toMatch(/display:\s*block/s);
    expect(rule).toMatch(/position:\s*fixed/s);
    expect(rule).toMatch(/inset:\s*0/s);
    expect(rule).toMatch(/background:\s*rgba\(0, 0, 0, 0\.5\)/s);
    expect(rule).toMatch(/z-index:\s*70/s);
  });

  it("<880px : .np-handle visible (barre de fermeture centrée)", () => {

    const h = media.match(/\.np-handle \{([^}]*)\}/s);
    expect(h, ".np-handle absent du bloc media").not.toBeNull();
    expect(h![1]).toMatch(/display:\s*flex/s);
    expect(media).toMatch(/\.np-handle span \{[^}]*width:\s*40px/s);
    expect(media).toMatch(/\.np-handle span \{[^}]*height:\s*4px/s);
  });
});
