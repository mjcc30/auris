import { describe, expect, it } from "vitest";
import { readStyles } from "./styles/readStyles";

// #436 — rangée d'icônes système en bas de la sidebar façon Nova.
// Régression par lecture de styles.css (comportement couvert par
// e2e/sysicons.spec.ts en navigateur réel).

const css = readStyles();

describe("icônes système de la sidebar #436", () => {
  it(".sys-icons : rangée horizontale épinglée au-dessus du footer .sysinfo", () => {
    expect(css).toMatch(/\.sys-icons \{[^}]*display:\s*flex/s);
    expect(css).toMatch(/\.sys-icons \{[^}]*border-top:\s*1px solid var\(--border\)/s);
  });

  it(".sys-ic : icône 44px (cible tactile) avec état actif en accent", () => {
    expect(css).toMatch(/\.sys-ic \{[^}]*width:\s*44px;\s*height:\s*44px/s);
    expect(css).toMatch(/\.sys-ic\.active \{[^}]*color:\s*var\(--accent\)/s);
  });

  it("en mobile <880px la rangée reste visible dans le tiroir de nav", () => {
    const m = css.match(/@media \(max-width: 879\.98px\) \{([\s\S]*?)\n\}/);
    expect(m).not.toBeNull();
    // pas de display:none sur .sys-icons en mobile
    expect(m![1]).not.toMatch(/\.sys-icons \{[^}]*display:\s*none/);
  });
});
