import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// #438 — états vides façon Nova : .empty-state centré en colonne (icône 48px
// dans un médaillon, titre, description atténuée, actions en rangée).
// Les comportements (navigation, modale ouverte) sont couverts par
// e2e/empty.spec.ts.

const css = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");

describe("états vides façon Nova #438", () => {
  it(".empty-state : colonne centrée, padding vertical généreux", () => {
    expect(css).toMatch(/\.empty-state \{[^}]*display:\s*flex/s);
    expect(css).toMatch(/\.empty-state \{[^}]*flex-direction:\s*column/s);
    expect(css).toMatch(/\.empty-state \{[^}]*align-items:\s*center/s);
    expect(css).toMatch(/\.empty-state \{[^}]*justify-content:\s*center/s);
    expect(css).toMatch(/\.empty-state \{[^}]*text-align:\s*center/s);
    expect(css).toMatch(/\.empty-state \{[^}]*padding:\s*64px 24px/s);
  });

  it(".empty-ic : médaillon 72px au radius --radius-xxl, icône svg 48px", () => {
    expect(css).toMatch(/\.empty-ic \{[^}]*width:\s*72px/s);
    expect(css).toMatch(/\.empty-ic \{[^}]*height:\s*72px/s);
    expect(css).toMatch(/\.empty-ic \{[^}]*border-radius:\s*var\(--radius-xxl\)/s);
    expect(css).toMatch(/\.empty-ic svg \{[^}]*width:\s*48px/s);
    expect(css).toMatch(/\.empty-ic svg \{[^}]*height:\s*48px/s);
  });

  it(".empty-title en couleur pleine, .empty-desc atténuée et bornée en largeur", () => {
    expect(css).toMatch(/\.empty-title \{[^}]*color:\s*var\(--text\)/s);
    expect(css).toMatch(/\.empty-desc \{[^}]*color:\s*var\(--text-dim\)/s);
    expect(css).toMatch(/\.empty-desc \{[^}]*max-width:\s*420px/s);
  });

  it(".empty-actions : rangée de boutons centrée avec retour à la ligne", () => {
    expect(css).toMatch(/\.empty-actions \{[^}]*display:\s*flex/s);
    expect(css).toMatch(/\.empty-actions \{[^}]*justify-content:\s*center/s);
    expect(css).toMatch(/\.empty-actions \{[^}]*flex-wrap:\s*wrap/s);
  });

  it(".empty conservé tel quel pour les états de chargement", () => {
    expect(css).toMatch(/\.empty \{[^}]*color:\s*var\(--text-dim\)/s);
  });
});
