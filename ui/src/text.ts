// Helpers texte / couleur purs (testés unitairement dans text.test.ts).

import type { SystemInfo } from "./api";
import { t } from "./i18n";

export function slugify(s: string): string {
  return s
    .toLowerCase()
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "") || "source";
}

/// Class of a track table's title cell (#902). A word of 16 characters or more
/// is wider than the column a phone leaves to titles: only then may it break,
/// since allowing it everywhere would reflow ordinary titles.
export function titleCellClass(title: string): string {
  return /\S{16}/.test(title) ? "cell-title long-word" : "cell-title";
}

/// A version as the page shows it (#1128). The server gives the name of the release
/// (`v0.9.1`, `nightly-6dc382ee`) or a bare number (Docker image): only that gets a "v".
export function versionName(version: string): string {
  return /^\d/.test(version) ? `v${version}` : version;
}

/// Compte traduit avec singulier/pluriel : cl(1, "titre", "titres") → « 1 titre ».
export function cl(n: number, one: string, many: string): string {
  return t(`{count} ${n === 1 ? one : many}`, { count: n });
}

/// Assombrit/éclaircit une couleur `#RRGGBB` (amt en [-255, 255]).
/// Presets de couleur d'accent proposés dans les réglages (#72).
export const ACCENT_PRESETS = ["#d4af37", "#51b289", "#ff8800", "#ff4d4d", "#2979ff", "#aa00ff", "#00bfa5", "#ffd600", "#f5f5f5"];

export function shade(hex: string, amt: number): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return hex;
  const n = parseInt(m[1], 16);
  const f = (x: number) => Math.max(0, Math.min(255, x + amt));
  const r = f((n >> 16) & 255), g = f((n >> 8) & 255), b = f(n & 255);
  return `#${((r << 16) | (g << 8) | b).toString(16).padStart(6, "0")}`;
}

/// Luminance relative WCAG 2.1 d'une couleur `#RRGGBB` (0 = noir, 1 = blanc).
export function luminance(hex: string): number {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return 0;
  const n = parseInt(m[1], 16);
  const lin = (c: number) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin((n >> 16) & 255) + 0.7152 * lin((n >> 8) & 255) + 0.0722 * lin(n & 255);
}

/// Ratio de contraste WCAG entre deux couleurs `#RRGGBB` (1..21).
export function contrastRatio(a: string, b: string): number {
  const la = luminance(a), lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

/// Ink à poser sur une couleur d'accent pour passer WCAG AA (>= 4.5:1) : noir ou blanc,
/// celui qui contraste le plus avec l'accent (#216).
export function onAccentFor(accent: string): "#000000" | "#ffffff" {
  return contrastRatio(accent, "#000000") >= contrastRatio(accent, "#ffffff") ? "#000000" : "#ffffff";
}

/// Applique thème / accent / fond au document (persisté côté backend).
/// Un thème hors dark/light/system est un pack CSS servi par `/api/packs/theme/{id}.css`
/// (embarqué ou déposé dans `<data-dir>/themes/`).
/** URL d'une issue « Bug report » guidée, pré-remplie (version, OS, sortie audio). */
export function bugReportUrl(sys: SystemInfo | null): string {
  const os = (sys?.os ?? "").toLowerCase();
  const osOpt = os.includes("windows") ? "Windows 10/11"
    : os.includes("macos") || os.includes("darwin") ? "macOS"
    : os.includes("linux") ? "Raspberry Pi OS / Debian / Ubuntu (Linux)"
    : "Autre";
  // #192 : le commit de build embarque la version exacte du binaire signalé.
  const version = sys ? `${sys.version} (${sys.git}, build ${sys.build_time})` : "inconnue";
  const p = new URLSearchParams({ template: "bug_report.yml", version, os: osOpt });
  if (sys?.audio_device) p.set("dac", sys.audio_device);
  return `https://github.com/mjcc30/auris/issues/new?${p.toString()}`;
}
