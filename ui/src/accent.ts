// Accent variables per theme (#900). The saved accent is written inline on
// <html>, so it wins over any stylesheet: it has to fit the theme in use.

import { ACCENT_PRESETS, contrastRatio, luminance, onAccentFor, shade } from "./text";

/** Of the built-in theme, or of the theme pack (`color-scheme: light`). */
type AccentScheme = "dark" | "light";

type AccentVars = Record<"--accent" | "--accent-dark" | "--accent-ink" | "--on-accent", string | null>;

/** Accent of a fresh install (auris-core settings, tokens.css). */
export const DEFAULT_ACCENT = ACCENT_PRESETS[0];

/** Share of the accent in the background of the playing row (tables.css). */
export const ROW_TINT = 0.14;

// WCAG 2.1 AA: icons, borders and focus ring / text.
const GRAPHIC_CONTRAST = 3;
const TEXT_CONTRAST = 4.5;

const GROUND_VARS = ["--bg", "--surface", "--surface-high", "--row-hover"];

/** `share` of color `a` over color `b`, both `#RRGGBB`. */
export function mix(a: string, b: string, share: number): string {
  const channel = (i: number) => {
    const at = (hex: string) => parseInt(hex.slice(i, i + 2), 16);
    return Math.round(at(a) * share + at(b) * (1 - share)).toString(16).padStart(2, "0");
  };
  return `#${channel(1)}${channel(3)}${channel(5)}`;
}

/** The accent, darkened step by step until it reaches `ratio` on every ground. */
function darkenedFor(accent: string, grounds: string[], ratio: number): string {
  let color = accent;
  for (let n = 1; n <= 255 && grounds.some((g) => contrastRatio(color, g) < ratio); n++) color = shade(accent, -n);
  return color;
}

/**
 * Accent variables for the saved accent and the real theme; `grounds` are the
 * background colors of that theme, `sheet` the accent its stylesheet declares.
 * The default gold gives way to that one (#911): `null` leaves the variable to
 * the stylesheet, theme-light.css or the pack.
 */
export function accentVars(saved: string, scheme: AccentScheme, grounds: string[], sheet = { accent: DEFAULT_ACCENT, ink: DEFAULT_ACCENT }): AccentVars {
  let accent = saved;
  if (saved.toLowerCase() === DEFAULT_ACCENT && sheet.accent.toLowerCase() !== DEFAULT_ACCENT) {
    if (sheet.ink !== sheet.accent || !/^#[0-9a-f]{6}$/i.test(sheet.accent)) {
      return { "--accent": null, "--accent-dark": null, "--accent-ink": null, "--on-accent": null };
    }
    accent = sheet.accent; // a pack that only declares --accent: derive the others from it
  }
  let color = accent;
  let ink = accent;
  if (scheme !== "dark") {
    // A pack may use `#rgb`, another color syntax or one dark surface: keep the usable light grounds.
    const usable = grounds
      .map((g) => g.replace(/^#(.)(.)(.)$/, "#$1$1$2$2$3$3"))
      .filter((g) => luminance(g) > 0.4);
    const light = usable.length ? usable : ["#ffffff"];
    color = darkenedFor(accent, light, GRAPHIC_CONTRAST);
    ink = darkenedFor(color, light.map((g) => mix(color, g, ROW_TINT)), TEXT_CONTRAST);
  }
  const onAccent = onAccentFor(color);
  let hover = shade(color, -20);
  // an accent already darkened can get too dark for black text: hover lighter instead
  if (scheme !== "dark" && contrastRatio(onAccent, hover) < TEXT_CONTRAST) hover = shade(color, 20);
  return { "--accent": color, "--accent-dark": hover, "--accent-ink": ink, "--on-accent": onAccent };
}

/** Writes the accent variables on `root`, whose theme (attribute, pack stylesheet) is already set. */
export function applyAccent(root: HTMLElement, accent: string, builtinLight: boolean): void {
  const style = getComputedStyle(root);
  const read = (name: string) => style.getPropertyValue(name).trim();
  const light = builtinLight || style.colorScheme.includes("light");
  // the inline accent of the previous call would hide the one of the stylesheet
  for (const name of ["--accent", "--accent-ink"]) root.style.removeProperty(name);
  const vars = accentVars(accent, light ? "light" : "dark", GROUND_VARS.map(read), { accent: read("--accent"), ink: read("--accent-ink") });
  // For the light rules of theme-light.css that a light pack needs too.
  root.dataset.scheme = light ? "light" : "dark";
  for (const [name, value] of Object.entries(vars)) root.style.setProperty(name, value);
}
