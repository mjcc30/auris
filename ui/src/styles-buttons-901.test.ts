import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

import { mix, ROW_TINT } from "./accent";
import { readStyles } from "./styles/readStyles";
import { contrastRatio } from "./text";

// #901: the primary button is outlined, the other buttons keep their own look.
// The painted colors are measured in e2e/buttons-901.spec.ts.

const css = readStyles().replace(/\/\*[\s\S]*?\*\//g, "");
const rule = (selector: string) => {
  const start = css.indexOf(`\n${selector} {`);
  expect(start, `no rule for ${selector}`).toBeGreaterThanOrEqual(0);
  return css.slice(start, css.indexOf("}", start));
};

describe("outlined primary button (#901)", () => {
  it("border, text and icon take the accent ink, on no fill of its own", () => {
    expect(rule(".btn")).toMatch(/border:\s*1px solid var\(--accent-ink\)/);
    expect(rule(".btn")).toMatch(/[^-]color:\s*var\(--accent-ink\)/);
    expect(rule(".btn")).toMatch(/background:\s*var\(--btn-ground, transparent\)/);
  });

  it("hover and press share the tint accent.ts computes the ink for", () => {
    const tint = rule(".btn:where(:is(:hover, :active):not(:disabled))");
    expect(tint).toContain(`color-mix(in srgb, var(--accent) ${Math.round(ROW_TINT * 100)}%, var(--btn-ground, transparent))`);
  });

  it("ghost stays neutral, danger stays filled in red, the player button stays filled", () => {
    expect(rule(".btn.ghost")).toMatch(/border:\s*1px solid var\(--border\);\s*color:\s*var\(--text\)/);
    expect(rule(".btn.danger")).toMatch(/background:\s*color-mix\(in srgb, var\(--error\) 75%, #000\)/);
    expect(rule(".btn.danger")).toMatch(/border-color:\s*transparent/);
    expect(css.slice(css.lastIndexOf("\n.controls .play {"))).toMatch(/^\n[^}]*background:\s*var\(--accent\)/);
  });

  it("does not move when reduced motion is asked", () => {
    const reduced = css.slice(css.indexOf("@media (prefers-reduced-motion: reduce)"));
    expect(reduced.slice(0, reduced.indexOf("\n}"))).toMatch(/\.btn:hover, \.btn:active[^{]*\{ transform: none; \}/);
  });

  it("classipod: the ink is readable on both ends of the page gradient, tinted or not", () => {
    const pack = readFileSync(fileURLToPath(new URL("../public/themes/classipod.css", import.meta.url)), "utf-8");
    const value = (name: string) => pack.match(new RegExp(`${name}:\\s*(#[0-9a-f]{6})`))![1];
    const stops = pack.match(/body \{[^}]*linear-gradient\(180deg, (#\w{6}) 0%, (#\w{6}) 100%\)/)!.slice(1);
    for (const ground of stops) {
      expect(contrastRatio(value("--accent-ink"), ground)).toBeGreaterThanOrEqual(4.5);
      expect(contrastRatio(value("--accent-ink"), mix(value("--accent"), ground, ROW_TINT))).toBeGreaterThanOrEqual(4.5);
    }
  });
});
