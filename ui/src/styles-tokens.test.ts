import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// Audit motion #217 : les durées de transition passent par les tokens
// --dur-fast (micro) / --dur-med (panneaux, modales, toasts), jamais en dur.

const css = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");

describe("tokens motion (#217)", () => {
  it("--dur-fast et --dur-med sont définis dans :root à côté de --ease", () => {
    expect(css).toMatch(/--ease:\s*cubic-bezier/);
    expect(css).toMatch(/--dur-fast:\s*150ms/);
    expect(css).toMatch(/--dur-med:\s*250ms/);
  });

  it("toute transition utilise var(--dur-*) avec var(--ease)", () => {
    const transitions = css.match(/transition:[^;}]+/g) ?? [];
    expect(transitions.length).toBeGreaterThan(10);
    // seule exception : la barre de progression (feedback continu, 0.4s)
    const offenders = transitions.filter((t) => /\d/.test(t) && !t.includes("0.4s"));
    expect(offenders).toEqual([]);
    for (const t of transitions) {
      if (t.includes("var(--ease)")) {
        expect(t).toMatch(/var\(--dur-(fast|med)\)|0\.4s/);
      }
    }
  });

  it("prefers-reduced-motion neutralise animations et transitions", () => {
    expect(css).toMatch(/@media \(prefers-reduced-motion: reduce\)/);
    expect(css).toMatch(/animation-duration:\s*0\.01ms !important/);
    expect(css).toMatch(/transition-duration:\s*0\.01ms !important/);
  });
});
