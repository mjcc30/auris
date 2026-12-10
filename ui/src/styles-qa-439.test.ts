import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// #439 — actions rapides épinglées sur l'Accueil : la carte « Épingler… »
// (ajout) est en pointillés, distincte des vraies tuiles.

const css = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");

describe("quick actions Accueil #439", () => {
  it(".card.qa-add : carte d'ajout en pointillés, fond transparent", () => {
    expect(css).toMatch(/\.card\.qa-add \{[^}]*border:\s*1px dashed var\(--border-strong\)/s);
    expect(css).toMatch(/\.card\.qa-add \{[^}]*background:\s*transparent/s);
  });

  it(".card.qa-add .cover : médaillon discret pour le +", () => {
    expect(css).toMatch(/\.card\.qa-add \.cover \{[^}]*background:\s*transparent/s);
    expect(css).toMatch(/\.card\.qa-add \.cover \{[^}]*color:\s*var\(--text-dim\)/s);
  });

  it(".qa-picker .qa-row : rangées du sélecteur (icône + nom + épingle)", () => {
    expect(css).toMatch(/\.qa-row \{[^}]*display:\s*flex/s);
    expect(css).toMatch(/\.qa-row \{[^}]*align-items:\s*center/s);
    expect(css).toMatch(/\.qa-row \.qa-name \{[^}]*flex:\s*1/s);
  });
});
