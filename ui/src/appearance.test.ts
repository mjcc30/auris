import { describe, expect, it } from "vitest";

import { BG_COVER, isCoverBackground, MODE_PALETTES, parsePackPalette } from "./appearance";

// #435 — apparence en cartes à aperçu : parsing des palettes de packs.

describe("appearance #435", () => {
  it("BG_COVER = 'cover' et isCoverBackground ne matche que ce sentinel", () => {
    expect(BG_COVER).toBe("cover");
    expect(isCoverBackground("cover")).toBe(true);
    expect(isCoverBackground(null)).toBe(false);
    expect(isCoverBackground(undefined)).toBe(false);
    expect(isCoverBackground("")).toBe(false);
    expect(isCoverBackground("https://example.test/fond.jpg")).toBe(false);
  });

  it("palettes des modes intégrés clair/sombre définies", () => {
    expect(MODE_PALETTES.light.bg).toBe("#f5f5f5");
    expect(MODE_PALETTES.dark.bg).toBe("#121212");
    expect(MODE_PALETTES.light.accent).toMatch(/^#[0-9a-f]{6}$/i);
    expect(MODE_PALETTES.dark.accent).toMatch(/^#[0-9a-f]{6}$/i);
  });

  it("parsePackPalette extrait les variables du bloc :root", () => {
    const css = `:root {\n  --bg: #0b1020;\n  --surface: #131a30;\n  --accent: #7c5cff;\n  --text: #e9edff;\n}\nbody { background: var(--bg); }`;
    const fb = { bg: "#000", surface: "#111", accent: "#d4af37", text: "#fff" };
    expect(parsePackPalette(css, fb)).toEqual({ bg: "#0b1020", surface: "#131a30", accent: "#7c5cff", text: "#e9edff" });
  });

  it("parsePackPalette retombe sur le fallback si une variable manque", () => {
    const fb = { bg: "#000", surface: "#111", accent: "#d4af37", text: "#fff" };
    expect(parsePackPalette(":root { --bg: #0b1020; }", fb)).toEqual({ bg: "#0b1020", surface: "#111", accent: "#d4af37", text: "#fff" });
    expect(parsePackPalette("body { color: red; }", fb)).toEqual(fb);
  });
});
