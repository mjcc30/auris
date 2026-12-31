import { readdirSync, readFileSync } from "node:fs";

import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";
import { readStyles } from "./styles/readStyles";

// Audit a11y #216 — contraste WCAG 2.1 AA mesuré sur chaque thème :
// dark (:root de styles.css), light ([data-theme="light"]) et chaque pack
// embarqué ui/public/themes/*.css (qui redéfinit :root par-dessus dark).
// Texte normal >= 4.5:1, UI graphique (icônes, focus) >= 3:1.

const css = readStyles();
const themesDir = new URL("../public/themes/", import.meta.url);

type Theme = { name: string; vars: Record<string, string>; pack?: string };

function varBlock(body: string): Record<string, string> {
  const vars: Record<string, string> = {};
  for (const m of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) vars[m[1]] = m[2].trim();
  return vars;
}

function rootVarsOf(cssText: string): Record<string, string> {
  const root = cssText.match(/:root\s*\{([^}]*)\}/);
  return root ? varBlock(root[1]) : {};
}

function themesOf(): Theme[] {
  const base = rootVarsOf(css);
  const themes: Theme[] = [{ name: "dark (:root)", vars: { ...base } }];
  // Every bare [data-theme="x"] block counts: the light one is not the only one of its theme (#951).
  const attr: Record<string, Record<string, string>> = {};
  for (const m of css.matchAll(/\[data-theme="([^"]+)"\]\s*\{([^}]*)\}/g)) {
    const [, name, body] = m;
    attr[name] = { ...attr[name], ...varBlock(body) };
  }
  for (const [name, vars] of Object.entries(attr)) themes.push({ name, vars: { ...base, ...vars } });
  // packs de thèmes embarqués : :root du pack posé sur le :root de base
  for (const f of readdirSync(themesDir).filter((f) => f.endsWith(".css")).sort()) {
    const pack = readFileSync(fileURLToPath(new URL(f, themesDir)), "utf-8");
    themes.push({ name: `pack ${f}`, vars: { ...base, ...rootVarsOf(pack) }, pack });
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

const themes = themesOf();

// #951: grounds painted by a rule of their own, not by a variable alone.
type Rgba = [number, number, number, number];

function colorOf(vars: Record<string, string>, value: string): Rgba {
  const v = value.trim();
  const ref = v.match(/^var\((--[\w-]+)\)$/);
  if (ref) return colorOf(vars, vars[ref[1]] ?? "");
  const hex = v.match(/^#([0-9a-f]{3}|[0-9a-f]{6})$/i);
  if (hex) {
    const h = hex[1].length === 3 ? hex[1].replace(/./g, "$&$&") : hex[1];
    return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)).concat(1) as Rgba;
  }
  const rgba = v.match(/^rgba\((\d+),\s*(\d+),\s*(\d+),\s*([\d.]+)\)$/);
  if (rgba) return rgba.slice(1).map(Number) as Rgba;
  const mixed = v.match(/^color-mix\(in srgb,\s*(.+?)\s+([\d.]+)%,\s*transparent\)$/);
  if (mixed) {
    const [r, g, b, a] = colorOf(vars, mixed[1]);
    return [r, g, b, (a * Number(mixed[2])) / 100];
  }
  throw new Error(`unsupported color: "${value}"`);
}

/** Background of `selector` in a theme: app rule, then the light rules, then the pack linked last. */
function groundOf(t: Theme, selector: string): Rgba {
  const lightPack = !!t.pack && /color-scheme:\s*light/.test(t.pack);
  const declared = (sheet: string, wanted: string) => {
    let value: string | undefined;
    for (const rule of sheet.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      if (!rule[1].split(",").some((s) => s.trim() === wanted)) continue;
      for (const d of rule[2].matchAll(/(?:^|;)\s*background(?:-color)?\s*:\s*([^;]+)/g)) value = d[1];
    }
    return value;
  };
  const value =
    (lightPack ? declared(css, `[data-theme="dark"][data-scheme="light"] ${selector}`) : undefined) ??
    (t.name === "light" ? declared(css, `[data-theme="light"] ${selector}`) : undefined) ??
    (t.pack ? declared(t.pack, selector) : undefined) ??
    declared(css, selector);
  if (!value) throw new Error(`${t.name}: no background for ${selector}`);
  return colorOf(t.vars, value);
}

/** Lowest contrast of a text color on a translucent ground, over the darkest and the lightest content. */
function worstContrast(t: Theme, fg: string, [r, g, b, a]: Rgba): number {
  const hex = (rgb: number[]) => "#" + rgb.map((c) => Math.round(c).toString(16).padStart(2, "0")).join("");
  const text = hex(colorOf(t.vars, `var(${fg})`).slice(0, 3));
  return Math.min(...[0, 255].map((under) => contrast(text, hex([r, g, b].map((c) => a * c + (1 - a) * under)))));
}

/** A community pack that only declares variables, light on the dark base. */
const COMMUNITY_PACK = `:root { color-scheme: light; --bg: #f0fff4; --surface: #ffffff; --surface-high: #dcf5e3;
  --text: #10261a; --text-dim: #3d5c49; }`;
const groundThemes: Theme[] = [
  ...themes,
  { name: "community pack", vars: { ...rootVarsOf(css), ...rootVarsOf(COMMUNITY_PACK) }, pack: COMMUNITY_PACK },
];

describe("a11y #951: grounds follow the theme", () => {
  const readable = (t: Theme, selector: string, texts: string[]) => {
    for (const fg of texts) {
      const r = worstContrast(t, fg, groundOf(t, selector));
      expect.soft(r, `${t.name}: ${fg} on ${selector} = ${r.toFixed(2)} < 4.5`).toBeGreaterThanOrEqual(4.5);
    }
  };

  it("the page title reaches 4.5:1 on its band, whatever scrolls under it", () => {
    for (const t of groundThemes) readable(t, ".topbar", ["--text"]);
  });

  it("the text of the player menus reaches 4.5:1", () => {
    for (const t of groundThemes) {
      for (const menu of [".output-menu", ".more-menu"]) readable(t, menu, ["--text", "--text-dim"]);
    }
  });

  // The built-in light theme is left out: #951 keeps the default themes as they were.
  it("the full-screen cover is readable with every theme pack", () => {
    for (const t of groundThemes.filter((t) => t.pack)) readable(t, ".zen", ["--text", "--text-dim"]);
  });

  it("keeps the exact grounds of the default themes", () => {
    const grounds = (name: string) =>
      [".topbar", ".output-menu", ".more-menu", ".zen"].map((s) => groundOf(themes.find((t) => t.name === name)!, s));
    expect(grounds("dark (:root)")).toEqual([[18, 18, 18, 0.92], [24, 24, 24, 0.97], [24, 24, 24, 0.97], [0, 0, 0, 0.92]]);
    expect(grounds("light")).toEqual([[245, 245, 245, 0.92], [255, 255, 255, 0.97], [255, 255, 255, 0.97], [0, 0, 0, 0.92]]);
  });
});

// #955: the status texts were written in colours made for dark grounds.
describe("a11y #955: status texts on light grounds", () => {
  const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const scheme = varBlock(rules.match(/\[data-scheme="light"\]\s*\{([^}]*)\}/)?.[1] ?? "");
  const light = [...themes.filter((t) => t.name === "light" || /color-scheme:\s*light/.test(t.pack ?? "")), groundThemes[groundThemes.length - 1]];

  it("has no pale colour a light scheme cannot replace", () => {
    expect(rules.match(/(?<![-\w])color:\s*(#ff8a8a|#eba01e|#ff6b6b|#c4b5fd|#ff6b64)\b/gi)).toBeNull();
  });

  it("gives each status ink 4.5:1 on every ground of a light theme", () => {
    expect(light.length).toBeGreaterThanOrEqual(3);
    for (const name of ["--err-ink", "--warn-ink", "--ai-ink"]) {
      for (const t of light) {
        for (const bg of ["--bg", "--surface", "--surface-high"]) {
          const r = contrast(scheme[name] ?? "#ffffff", resolve(t.vars, t.vars[bg]));
          expect.soft(r, `${t.name}: ${name} on ${bg} = ${r.toFixed(2)}`).toBeGreaterThanOrEqual(4.5);
        }
      }
    }
  });

  it("writes light text on the black full-screen cover of the light theme", () => {
    const meta = varBlock(rules.match(/\[data-theme="light"\] \.zen \.zen-meta\s*\{([^}]*)\}/)?.[1] ?? "");
    const t = themes.find((t) => t.name === "light")!;
    const ground = groundOf(t, ".zen");
    for (const name of ["--text", "--text-dim"]) {
      const r = worstContrast({ name: t.name, vars: { ...t.vars, ...meta } }, name, ground);
      expect.soft(r, `${name} = ${r.toFixed(2)}`).toBeGreaterThanOrEqual(4.5);
    }
  });
});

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

describe("a11y #216 — contraste WCAG 2.1 AA par thème (dark, light, packs)", () => {
  it("au moins 4 thèmes définis (dark + light + packs embarqués)", () => {
    expect(themes.length).toBeGreaterThanOrEqual(4);
  });

  it("chaque thème définit --bg, --surface, --text, --text-dim, --accent, --on-accent", () => {
    for (const t of themes) {
      for (const v of ["--bg", "--surface", "--text", "--text-dim", "--accent", "--on-accent"]) {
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

  it("mouvement réduit : prefers-reduced-motion neutralise animations et transitions", () => {
    const m = css.match(/@media \(prefers-reduced-motion: reduce\)\s*\{([\s\S]*?)\n\}/);
    expect(m, "bloc @media (prefers-reduced-motion: reduce) absent").toBeTruthy();
    expect(m![1]).toMatch(/animation-duration:\s*0\.01ms !important/);
    expect(m![1]).toMatch(/transition-duration:\s*0\.01ms !important/);
    expect(m![1]).toMatch(/animation-iteration-count:\s*1 !important/); // #905: no loop
  });
});
