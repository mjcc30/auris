import { readFileSync } from "node:fs";

import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

// Audit a11y #216 — contraste WCAG 2.1 AA mesuré sur chaque thème du CSS.
// Texte normal >= 4.5:1, UI graphique (icônes, focus) >= 3:1.

const css = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");

type Theme = { name: string; vars: Record<string, string> };

function varBlock(body: string): Record<string, string> {
  const vars: Record<string, string> = {};
  for (const m of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) vars[m[1]] = m[2].trim();
  return vars;
}

function themesOf(css: string): Theme[] {
  const root = css.match(/:root\s*\{([^}]*)\}/);
  const base = root ? varBlock(root[1]) : {};
  const themes: Theme[] = [{ name: "dark (:root)", vars: { ...base } }];
  const seen = new Set<string>();
  for (const m of css.matchAll(/\[data-theme="([^"]+)"\]\s*\{([^}]*)\}/g)) {
    const [, name, body] = m;
    if (seen.has(name)) continue;
    if (!/^\s*(--[\w-]+\s*:[^;}]*;?\s*)+$/.test(body)) continue; // bloc de vars uniquement
    seen.add(name);
    themes.push({ name, vars: { ...base, ...varBlock(body) } });
  }
  return themes;
}

function resolve(vars: Record<string, string>, v: string): string {
  const m = v.match(/^var\((--[\w-]+)\)$/);
  return m ? vars[m[1]] ?? v : v;
}

function lin(c: number): number {
  const s = c / 255;
  return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
}

function luminance(hex: string): number {
  let h = hex.replace("#", "");
  if (h.length === 3) h = h.split("").map((c) => c + c).join("");
  const r = parseInt(h.slice(0, 2), 16), g = parseInt(h.slice(2, 4), 16), b = parseInt(h.slice(4, 6), 16);
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function contrast(a: string, b: string): number {
  const la = luminance(a), lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

const themes = themesOf(css);

// paires texte (seuil 4.5) : var couleur -> fonds possibles
const TEXT_PAIRS: [string, string[]][] = [
  ["--text", ["--bg", "--surface", "--surface-high"]],
  ["--text-dim", ["--bg", "--surface", "--surface-high"]],
  ["--error", ["--bg", "--surface"]],
  ["--accent-ink", ["--surface", "--surface-high"]], // utilisé comme couleur de texte (ligne en cours, cœur)
  ["--dsd", ["--surface"]], // badge texte
  ["--hires", ["--surface"]], // badge texte
  ["--on-accent", ["--accent"]], // texte des boutons primaires
];
// paires graphiques (seuil 3.0) : focus, icônes actives
const GFX_PAIRS: [string, string[]][] = [["--accent", ["--bg", "--surface", "--surface-high"]]];

describe("a11y #216 — contraste WCAG 2.1 AA par thème", () => {
  it("au moins 2 thèmes définis (dark + light)", () => {
    expect(themes.length).toBeGreaterThanOrEqual(2);
  });

  it("chaque thème définit --bg, --surface, --text, --text-dim, --accent", () => {
    for (const t of themes) {
      for (const v of ["--bg", "--surface", "--text", "--text-dim", "--accent"]) {
        expect(t.vars[v], `${t.name}: ${v} manquant`).toBeDefined();
      }
    }
  });

  it("texte : contraste >= 4.5:1 sur chaque thème", () => {
    for (const t of themes) {
      for (const [fg, bgs] of TEXT_PAIRS) {
        const fgHex = resolve(t.vars, t.vars[fg] ?? "");
        if (!/^#[0-9a-fA-F]{3,6}$/.test(fgHex)) continue; // rgba ou autre : ignoré ici
        for (const bg of bgs) {
          const bgHex = resolve(t.vars, t.vars[bg] ?? "");
          if (!/^#[0-9a-fA-F]{3,6}$/.test(bgHex)) continue;
          const r = contrast(fgHex, bgHex);
          expect(r, `${t.name}: ${fg} (${fgHex}) sur ${bg} (${bgHex}) = ${r.toFixed(2)} < 4.5`).toBeGreaterThanOrEqual(4.5);
        }
      }
    }
  });

  it("éléments graphiques (focus, icônes actives) : contraste >= 3:1", () => {
    for (const t of themes) {
      for (const [fg, bgs] of GFX_PAIRS) {
        const fgHex = resolve(t.vars, t.vars[fg] ?? "");
        for (const bg of bgs) {
          const bgHex = resolve(t.vars, t.vars[bg] ?? "");
          if (!/^#[0-9a-fA-F]{3,6}$/.test(fgHex) || !/^#[0-9a-fA-F]{3,6}$/.test(bgHex)) continue;
          const r = contrast(fgHex, bgHex);
          expect(r, `${t.name}: ${fg} sur ${bg} = ${r.toFixed(2)} < 3.0`).toBeGreaterThanOrEqual(3);
        }
      }
    }
  });

  it("focus clavier visible : outline 2px en --accent sur :focus-visible", () => {
    expect(css).toMatch(/:focus-visible\s*\{[^}]*outline:\s*2px solid var\(--accent\)/);
  });
});
