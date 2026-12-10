import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// #435 — cartes à aperçu façon Nova (Apparence) + glow de pochette en fond.
// Régression par lecture de styles.css (valeurs calculées couvertes par
// e2e/appearance.spec.ts en navigateur réel).

const css = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");

describe("apparence en cartes #435", () => {
  it("grille de cartes .app-cards avec .app-card sélectionnable (bordure accent si active)", () => {
    expect(css).toMatch(/\.app-cards \{[^}]*display:\s*grid/s);
    expect(css).toMatch(/\.set-row \.app-cards[^}]*flex:\s*1 1 100%/s);
    expect(css).toMatch(/\.app-card \{[^}]*cursor:\s*pointer/s);
    expect(css).toMatch(/\.app-card\.active \{[^}]*border-color:\s*var\(--accent\)/s);
  });

  it("miniature d'aperçu .app-preview (rail + blocs)", () => {
    expect(css).toMatch(/\.app-preview \{/);
    expect(css).toMatch(/\.pv-rail \{/);
    expect(css).toMatch(/\.pv-main \{/);
    expect(css).toMatch(/\.pv-block \{/);
  });

  it("glow de pochette en arrière-plan : .bg-glow fixe, flou 110px, derrière le contenu", () => {
    expect(css).toMatch(/\.bg-glow \{[^}]*position:\s*fixed/s);
    expect(css).toMatch(/\.bg-glow \{[^}]*filter:\s*blur\(110px\)/s);
    expect(css).toMatch(/\.bg-glow \{[^}]*z-index:\s*-1/s);
    expect(css).toMatch(/\.bg-glow \{[^}]*pointer-events:\s*none/s);
  });

  it("en mobile <880px les cartes restent sur au moins 2 colonnes", () => {
    const m = css.match(/@media \(max-width: 879\.98px\) \{([\s\S]*?)\n\}/);
    expect(m).not.toBeNull();
    expect(m![1]).toMatch(/\.app-cards \{[^}]*minmax\(\s*100px/s);
  });
});
