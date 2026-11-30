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

/// Compte traduit avec singulier/pluriel : cl(1, "titre", "titres") → « 1 titre ».
export function cl(n: number, one: string, many: string): string {
  return t(`{count} ${n === 1 ? one : many}`, { count: n });
}

/// Assombrit/éclaircit une couleur `#RRGGBB` (amt en [-255, 255]).
/// Presets de couleur d'accent proposés dans les réglages (#72).
export const ACCENT_PRESETS = ["#1ed760", "#ff8800", "#ff4d4d", "#2979ff", "#aa00ff", "#00bfa5", "#ffd600", "#f5f5f5"];

export function shade(hex: string, amt: number): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return hex;
  const n = parseInt(m[1], 16);
  const f = (x: number) => Math.max(0, Math.min(255, x + amt));
  const r = f((n >> 16) & 255), g = f((n >> 8) & 255), b = f(n & 255);
  return `#${((r << 16) | (g << 8) | b).toString(16).padStart(6, "0")}`;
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
