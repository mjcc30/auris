// #435 — Apparence en cartes à aperçu façon Nova.
// Helpers purs : palettes des aperçus de cartes + parsing des variables d'un
// pack de thème CSS (pour colorier l'aperçu d'un pack sans le charger).

/** Sentinel stocké dans settings.appearance.background pour « Pochette (glow) ». */
export const BG_COVER = "cover";

export interface Palette {
  bg: string;
  surface: string;
  accent: string;
  text: string;
}

/** Palettes des modes intégrés (clair / sombre). */
export const MODE_PALETTES: Record<string, Palette> = {
  light: { bg: "#f5f5f5", surface: "#ffffff", accent: "#7a5e14", text: "#1a1a1a" },
  dark: { bg: "#121212", surface: "#181818", accent: "#d4af37", text: "#ffffff" },
};

/** Extrait --bg/--surface/--accent/--text du bloc :root d'un pack CSS. */
export function parsePackPalette(css: string, fallback: Palette): Palette {
  const root = css.match(/:root\s*\{([\s\S]*?)\}/);
  const body = root ? root[1] : css;
  const get = (name: string) => {
    const m = body.match(new RegExp(name + "\\s*:\\s*([^;]+);"));
    return m ? m[1].trim() : null;
  };
  return {
    bg: get("--bg") ?? fallback.bg,
    surface: get("--surface") ?? fallback.surface,
    accent: get("--accent") ?? fallback.accent,
    text: get("--text") ?? fallback.text,
  };
}

/** Vrai si la valeur de background demande le glow dynamique de la pochette. */
export function isCoverBackground(bg: string | null | undefined): boolean {
  return bg === BG_COVER;
}
