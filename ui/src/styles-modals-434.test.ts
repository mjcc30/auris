import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// #434 — modales façon Nova : scrim rgba(8,8,7,.8) partagé, carte radius 24px
// + --shadow-modal, pied de modale en colonne avec primaire pleine largeur en
// bas, action destructrice en rouge. Les valeurs calculées en navigateur réel
// sont couvertes par e2e/modals.spec.ts.

const css = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");

describe("modales façon Nova #434", () => {
  it("token --scrim défini (sombre rgba(8,8,7,.8), clair plus léger)", () => {
    expect(css).toMatch(/--scrim:\s*rgba\(8,\s*8,\s*7,\s*0\.8\)/);
    const light = css.match(/\[data-theme="light"\] \{([\s\S]*?)\n\}/);
    expect(light).not.toBeNull();
    expect(light![1]).toMatch(/--scrim:\s*rgba\(8,\s*8,\s*7,/);
  });

  it(".modal-bg (scrim partagé) utilise var(--scrim)", () => {
    expect(css).toMatch(/\.modal-bg \{[^}]*background:\s*var\(--scrim\)/s);
  });

  it("carte modale : radius 24px (--radius-xxl) + ombre --shadow-modal Nova", () => {
    expect(css).toMatch(/--shadow-modal:\s*0 24px 48px -12px rgba\(0,\s*0,\s*0,\s*0\.6\)/);
    expect(css).toMatch(/\.modal \{[^}]*border-radius:\s*var\(--radius-xxl\)/s);
  });

  it("pied de modale en colonne, boutons pleine largeur, primaire (non ghost) en bas", () => {
    expect(css).toMatch(/\.modal-foot \{[^}]*flex-direction:\s*column/s);
    expect(css).toMatch(/\.modal-foot \.btn \{[^}]*width:\s*100%/s);
    expect(css).toMatch(/\.modal-foot \.btn:not\(\.ghost\) \{[^}]*order:\s*[1-9]/s);
  });

  it("action destructrice en rouge : .btn.danger sur --error", () => {
    expect(css).toMatch(/\.btn\.danger \{[^}]*var\(--error\)/s);
  });

  it("chips segmentés disponibles dans les modales (.modal .seg)", () => {
    expect(css).toMatch(/\.modal \.seg \{/);
  });
});
