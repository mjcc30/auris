import { readFileSync } from "node:fs";

import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

// #433 — design tokens façon Nova : échelle de rayons, ombres, cibles tactiles.
// Régression par lecture de styles.css (les valeurs calculées sont couvertes
// par e2e/tokens.spec.ts en navigateur réel).

const css = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");

describe("tokens forme #433 (échelle de rayons Nova + cibles tactiles)", () => {

  it("--radius-xxs..xxl et --tap-min sont définis dans :root", () => {

    const expected: [string, string][] = [
      ["--radius-xxs", "2px"], ["--radius-xs", "4px"], ["--radius-sm", "8px"],
      ["--radius-md", "10px"], ["--radius-lg", "16px"], ["--radius-xl", "20px"],
      ["--radius-xxl", "24px"], ["--tap-min", "56px"],
    ];
    for (const [tok, val] of expected) {
      expect(css).toMatch(new RegExp(tok + ":\\s*" + val));
    }
    // alias historique conservé
    expect(css).toMatch(/--radius:\s*var\(--radius-sm\)/);
  });

  it("ombres card / cover / modal présentes", () => {

    expect(css).toMatch(/--shadow-card:/);
    expect(css).toMatch(/--shadow-cover:/);
    expect(css).toMatch(/--shadow-modal:/);
  });

  it("cartes 16px, covers 24px + ombre, bouton primaire 16px, icon-btn 44px", () => {

    expect(css).toMatch(/\.card \{[^}]*border-radius:\s*var\(--radius-lg\)/s);
    expect(css).toMatch(/\.cover \{[^}]*border-radius:\s*var\(--radius-xxl\)/s);
    expect(css).toMatch(/\.cover \{[^}]*box-shadow:\s*var\(--shadow-cover\)/s);
    expect(css).toMatch(/\.btn \{[^}]*border-radius:\s*var\(--radius-lg\)/s);
    expect(css).toMatch(/\.icon-btn \{[^}]*width:\s*44px;\s*height:\s*44px/s);
  });

  it("cibles tactiles : min-height var(--tap-min) sur .btn en < 880px", () => {

    const m = css.match(/@media \(max-width: 879\.98px\) \{([\s\S]*?)\n\}/);
    expect(m).not.toBeNull();
    expect(m![1]).toMatch(/\.btn \{\s*min-height:\s*var\(--tap-min\)/);
  });
});
