import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

import { accentVars, BASE_SHEET as BASE, DEFAULT_ACCENT, mix, ROW_TINT } from "./accent";
import { MODE_PALETTES } from "./appearance";
import { readStyles } from "./styles/readStyles";
import { ACCENT_PRESETS, contrastRatio, shade } from "./text";

const css = readStyles();

/** Variables of the first block of `selector` that declares --accent, `var(--x)` resolved. */
function cssVars(selector: string, sheet = css): Record<string, string> {
  const body = sheet.split(`${selector} {`).slice(1).map((s) => s.split("}")[0]).find((s) => s.includes("--accent:"))!;
  const vars = Object.fromEntries([...body.matchAll(/(--[\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2]]));
  for (const [k, v] of Object.entries(vars)) vars[k] = vars[v.match(/^var\((.+)\)$/)?.[1] ?? ""] ?? v;
  return vars;
}

const light = cssVars('[data-theme="light"]');
const LIGHT = [light["--bg"], light["--surface"], light["--surface-high"], light["--row-hover"]];
const CLASSIPOD = ["#cfd3d9", "#eceef1", "#ffffff", "#e2e6eb"];
const DARK = ["#121212", "#181818", "#282828", "#1f1f1f"];
const AURORA = ["#0b1020", "#131a30", "#1d2745", "#1f1f1f"];
const PALE_YELLOW = "#fff3a0";
const SATURATED_BLUE = "#0000ff";
const CUSTOM = [...ACCENT_PRESETS.filter((c) => c !== DEFAULT_ACCENT), PALE_YELLOW, SATURATED_BLUE, "#2f6fd0"];

function expectReadable(vars: Record<string, string | null>, grounds: string[], label: string) {
  const [accent, hover, ink, onAccent] = ["--accent", "--accent-dark", "--accent-ink", "--on-accent"].map((k) => vars[k]!);
  for (const g of grounds) {
    expect(contrastRatio(accent, g), `${label}: --accent ${accent} on ${g}`).toBeGreaterThanOrEqual(3);
    expect(contrastRatio(ink, g), `${label}: --accent-ink ${ink} on ${g}`).toBeGreaterThanOrEqual(4.5);
    // the playing row tints its ground with the accent (tables.css)
    expect(contrastRatio(ink, mix(accent, g, ROW_TINT)), `${label}: ink on tinted ${g}`).toBeGreaterThanOrEqual(4.5);
  }
  expect(contrastRatio(onAccent, accent), `${label}: --on-accent`).toBeGreaterThanOrEqual(4.5);
  expect(contrastRatio(onAccent, hover), `${label}: --on-accent on a hovered button ${hover}`).toBeGreaterThanOrEqual(4.5);
}

describe("accentVars, dark (#900): exactly what applyAppearance wrote before", () => {
  // Literal values recorded from main before the change; the last column is the
  // ink of an accent too dark to be read as button text (#901), else the accent.
  it.each([
    ["#D4AF37", "#c09b23", "#000000"],
    ["#d4af37", "#c09b23", "#000000"],
    ["#51b289", "#3d9e75", "#000000"],
    ["#ff8800", "#eb7400", "#000000"],
    ["#ff4d4d", "#eb3939", "#000000", "#ff6b6b"],
    ["#2979ff", "#1565eb", "#000000", "#4c9cff"],
    ["#aa00ff", "#9600eb", "#ffffff", "#ec42ff"],
    ["#00bfa5", "#00ab91", "#000000"],
    ["#ffd600", "#ebc200", "#000000"],
    ["#f5f5f5", "#e1e1e1", "#000000"],
    ["#fff3a0", "#ebdf8c", "#000000"],
    ["#0000ff", "#0000eb", "#ffffff", "#8080ff"],
  ])("%s", (accent, dark, on, ink = accent) => {
    expect(accentVars(accent, "dark", ["#121212", "#181818", "#282828"])).toEqual({
      "--accent": accent, "--accent-dark": dark, "--accent-ink": ink, "--on-accent": on,
    });
  });

  it.each([DEFAULT_ACCENT, ...CUSTOM])("%s: the ink is readable on dark grounds, tinted or not (#901)", (accent) => {
    for (const grounds of [DARK, AURORA]) {
      const ink = accentVars(accent, "dark", grounds)["--accent-ink"]!;
      for (const g of grounds) {
        expect(contrastRatio(ink, g), `${ink} on ${g}`).toBeGreaterThanOrEqual(4.5);
        expect(contrastRatio(ink, mix(accent, g, ROW_TINT)), `${ink} on tinted ${g}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it("reads #rgb grounds and skips those it cannot use (other syntax, light surface)", () => {
    const expected = accentVars("#aa00ff", "dark", ["#111111"]);
    expect(accentVars("#aa00ff", "dark", ["#111", "", "rgb(1 2 3)", "#f0f0f0"])).toEqual(expected);
    expect(accentVars("#aa00ff", "dark", [])["--accent-ink"]).not.toBe("#aa00ff");
  });
});

describe("accentVars, light theme (#900)", () => {
  it("the default gold leaves the values to theme-light.css, whatever its case", () => {
    const fromStylesheet = { "--accent": null, "--accent-dark": null, "--accent-ink": null, "--on-accent": null };
    const sheet = { accent: light["--accent"], ink: light["--accent-ink"], hover: light["--accent-dark"], onAccent: light["--on-accent"] };
    expect(accentVars("#D4AF37", "light", LIGHT, sheet)).toEqual(fromStylesheet);
    expect(accentVars("#d4af37", "light", LIGHT, sheet)).toEqual(fromStylesheet);
  });

  it("the gold of theme-light.css is readable, and the settings preview shows it", () => {
    expectReadable(light, LIGHT, "theme-light.css");
    expect(MODE_PALETTES.light.accent).toBe(light["--accent"]);
  });

  it.each(CUSTOM)("custom accent %s is readable", (accent) => {
    expectReadable(accentVars(accent, "light", LIGHT), LIGHT, accent);
  });

  it("darkens only as much as needed", () => {
    const worst = (c: string) => Math.min(...LIGHT.map((g) => contrastRatio(c, g)));
    for (const accent of CUSTOM) {
      const v = accentVars(accent, "light", LIGHT)["--accent"]!;
      if (v !== accent) expect(worst(shade(v, 1)), `${accent} -> ${v}`).toBeLessThan(3.05);
      else expect(worst(accent)).toBeGreaterThanOrEqual(3);
    }
    expect(accentVars(SATURATED_BLUE, "light", LIGHT)["--accent"]).toBe(SATURATED_BLUE);
  });
});

describe("accentVars, light theme pack (#900)", () => {
  it.each([DEFAULT_ACCENT, ...CUSTOM])("%s is readable on the grounds of classipod", (accent) => {
    expectReadable(accentVars(accent, "light", CLASSIPOD), CLASSIPOD, accent);
  });

  it("reads #rgb grounds and skips those it cannot use (other syntax, dark surface)", () => {
    const expected = accentVars("#ffd600", "light", ["#ffffff"]);
    expect(accentVars("#ffd600", "light", ["#FFF", "", "rgb(1 2 3)", "#101010"])).toEqual(expected);
    expect(accentVars("#ffd600", "light", [])).toEqual(expected);
  });
});

describe("built-in theme packs (#911)", () => {
  const packVars = (id: string) =>
    cssVars(":root", readFileSync(fileURLToPath(new URL(`../public/themes/${id}.css`, import.meta.url)), "utf-8"));
  const groundsOf = (v: Record<string, string>) =>
    ["--bg", "--surface", "--surface-high", "--row-hover"].map((name) => v[name]).filter(Boolean);
  const FROM_STYLESHEET = { "--accent": null, "--accent-dark": null, "--accent-ink": null, "--on-accent": null };

  it.each(["aurora", "classipod", "timon", "timon-light"])("%s: the default gold gives way to the accent of the pack, readable", (id) => {
    const v = packVars(id);
    const scheme = v["--bg"] > "#8" ? "light" : "dark";
    const sheet = { accent: v["--accent"], ink: v["--accent-ink"], hover: v["--accent-dark"], onAccent: v["--on-accent"] };
    for (const [name, value] of Object.entries(accentVars("#D4AF37", scheme, groundsOf(v), sheet))) {
      expect(value ?? v[name], name).toBe(v[name]);
    }
    expectReadable(v, groundsOf(v), id);
    expect(accentVars("#2979ff", scheme, groundsOf(v), sheet), "a chosen accent wins").toEqual(accentVars("#2979ff", scheme, groundsOf(v)));
  });

  it.each(["timon", "timon-light"])("%s: text and icons are readable on every surface, chrome included", (id) => {
    const v = packVars(id);
    for (const ground of [...groundsOf(v), v["--player-bg"]]) {
      expect(contrastRatio(v["--text"], ground), `--text on ${ground}`).toBeGreaterThanOrEqual(7);
      expect(contrastRatio(v["--text-dim"], ground), `--text-dim on ${ground}`).toBeGreaterThanOrEqual(4.5);
      expect(contrastRatio(v["--accent-ink"], ground), `--accent-ink on ${ground}`).toBeGreaterThanOrEqual(4.5);
      expect(contrastRatio(v["--accent"], ground), `--accent on ${ground}`).toBeGreaterThanOrEqual(3);
      expect(contrastRatio(v["--error"], ground), `--error on ${ground}`).toBeGreaterThanOrEqual(4.5);
    }
  });

  it.each(CUSTOM)("timon-light: custom accent %s is readable", (accent) => {
    const v = packVars("timon-light");
    expectReadable(accentVars(accent, "light", groundsOf(v)), groundsOf(v), accent);
  });

  it("a pack with only --accent gets its missing variables derived from it", () => {
    const sheet = { ...BASE, accent: "#ffd600", ink: "#ffd600" };
    expect(accentVars("#d4af37", "light", CLASSIPOD, sheet)).toEqual(accentVars("#ffd600", "light", CLASSIPOD));
    expect(accentVars("#d4af37", "dark", ["#121212"], sheet)["--accent"]).toBe("#ffd600");
  });

  it.each(["dark", "light"] as const)("a #rgb pack accent counts as its long form, %s", (scheme) => {
    const grounds = scheme === "dark" ? ["#121212"] : CLASSIPOD;
    const short = accentVars("#d4af37", scheme, grounds, { ...BASE, accent: "#06C", ink: "#06C" });
    expect(short).toEqual(accentVars("#d4af37", scheme, grounds, { ...BASE, accent: "#0066cc", ink: "#0066cc" }));
    expect(short["--accent"]).toBe("#0066cc");
    expect(contrastRatio(short["--on-accent"]!, "#0066cc")).toBeGreaterThanOrEqual(4.5);
  });

  it.each(["#1e40af", "#06c", "#7c5cff", "#ffd600"])("a pack with %s and its own ink only: button colors derived, no gold hover", (accent) => {
    const long = accent.length === 4 ? "#0066cc" : accent;
    for (const scheme of ["dark", "light"] as const) {
      const vars = accentVars("#d4af37", scheme, ["#121212"], { ...BASE, accent, ink: "#93c5fd" });
      expect(vars).toMatchObject({ "--accent": null, "--accent-ink": null });
      expect(contrastRatio(vars["--on-accent"]!, long)).toBeGreaterThanOrEqual(4.5);
      expect(contrastRatio(vars["--on-accent"]!, vars["--accent-dark"]!)).toBeGreaterThanOrEqual(4.5);
      expect([shade(long, -20), shade(long, 20)]).toContain(vars["--accent-dark"]);
    }
  });

  it("keeps the button color a pack declares, derives only the missing one", () => {
    const sheet = { ...BASE, accent: "#1e40af", ink: "#93c5fd" };
    expect(accentVars("#d4af37", "dark", ["#121212"], { ...sheet, hover: "#1b3a9e" })).toEqual({ ...FROM_STYLESHEET, "--on-accent": "#ffffff" });
    expect(accentVars("#d4af37", "dark", ["#121212"], { ...sheet, onAccent: "#fff" })).toEqual({ ...FROM_STYLESHEET, "--accent-dark": shade("#1e40af", -20) });
  });

  it("a pack without an accent, or with one we cannot compute on, is left alone", () => {
    const gold = accentVars("#d4af37", "light", CLASSIPOD);
    expect(gold["--accent"]).not.toBeNull();
    expect(accentVars("#d4af37", "light", CLASSIPOD, BASE)).toEqual(gold);
    const hsl = "hsl(24 90% 77%)";
    expect(accentVars("#d4af37", "dark", ["#121212"], { ...BASE, accent: hsl, ink: hsl })).toEqual(FROM_STYLESHEET);
  });
});

describe("values shared with the stylesheet", () => {
  it("BASE_SHEET is the accent set of tokens.css", () => {
    const base = cssVars(":root");
    expect(BASE).toEqual({ accent: base["--accent"], ink: base["--accent-ink"], hover: base["--accent-dark"], onAccent: base["--on-accent"] });
    expect(BASE.accent).toBe(DEFAULT_ACCENT);
  });

  it("ROW_TINT is the tint of the playing row", () => {
    expect(css).toMatch(new RegExp(`tr\\.playing td \\{[^}]*var\\(--accent\\) ${Math.round(ROW_TINT * 100)}%`));
  });
});
