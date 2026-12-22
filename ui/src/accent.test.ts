import { describe, expect, it } from "vitest";

import { accentVars, DEFAULT_ACCENT, mix, ROW_TINT } from "./accent";
import { MODE_PALETTES } from "./appearance";
import { readStyles } from "./styles/readStyles";
import { ACCENT_PRESETS, contrastRatio, shade } from "./text";

const css = readStyles();

/** Variables of the first block of `selector` that declares --accent, `var(--x)` resolved. */
function cssVars(selector: string): Record<string, string> {
  const body = css.split(`${selector} {`).slice(1).map((s) => s.split("}")[0]).find((s) => s.includes("--accent:"))!;
  const vars = Object.fromEntries([...body.matchAll(/(--[\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2]]));
  for (const [k, v] of Object.entries(vars)) vars[k] = vars[v.match(/^var\((.+)\)$/)?.[1] ?? ""] ?? v;
  return vars;
}

const light = cssVars('[data-theme="light"]');
const LIGHT = [light["--bg"], light["--surface"], light["--surface-high"], light["--row-hover"]];
const CLASSIPOD = ["#cfd3d9", "#eceef1", "#ffffff", "#e2e6eb"];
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
  // Literal values recorded from main before the change.
  it.each([
    ["#D4AF37", "#c09b23", "#000000"],
    ["#d4af37", "#c09b23", "#000000"],
    ["#51b289", "#3d9e75", "#000000"],
    ["#ff8800", "#eb7400", "#000000"],
    ["#ff4d4d", "#eb3939", "#000000"],
    ["#2979ff", "#1565eb", "#000000"],
    ["#aa00ff", "#9600eb", "#ffffff"],
    ["#00bfa5", "#00ab91", "#000000"],
    ["#ffd600", "#ebc200", "#000000"],
    ["#f5f5f5", "#e1e1e1", "#000000"],
    ["#fff3a0", "#ebdf8c", "#000000"],
    ["#0000ff", "#0000eb", "#ffffff"],
  ])("%s", (accent, dark, on) => {
    expect(accentVars(accent, "dark", ["#121212", "#181818", "#282828"])).toEqual({
      "--accent": accent, "--accent-dark": dark, "--accent-ink": accent, "--on-accent": on,
    });
  });
});

describe("accentVars, light theme (#900)", () => {
  it("the default gold leaves the values to theme-light.css, whatever its case", () => {
    const fromStylesheet = { "--accent": null, "--accent-dark": null, "--accent-ink": null, "--on-accent": null };
    expect(accentVars("#D4AF37", "light", LIGHT)).toEqual(fromStylesheet);
    expect(accentVars("#d4af37", "light", LIGHT)).toEqual(fromStylesheet);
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
    expectReadable(accentVars(accent, "light-pack", CLASSIPOD), CLASSIPOD, accent);
  });

  it("reads #rgb grounds and skips those it cannot use (other syntax, dark surface)", () => {
    const expected = accentVars("#ffd600", "light-pack", ["#ffffff"]);
    expect(accentVars("#ffd600", "light-pack", ["#FFF", "", "rgb(1 2 3)", "#101010"])).toEqual(expected);
    expect(accentVars("#ffd600", "light-pack", [])).toEqual(expected);
  });
});

describe("values shared with the stylesheet", () => {
  it("DEFAULT_ACCENT is --accent of tokens.css", () => {
    expect(cssVars(":root")["--accent"]).toBe(DEFAULT_ACCENT);
  });

  it("ROW_TINT is the tint of the playing row", () => {
    expect(css).toMatch(new RegExp(`tr\\.playing td \\{[^}]*var\\(--accent\\) ${Math.round(ROW_TINT * 100)}%`));
  });
});
