// Logique pure du catalogue de thèmes + modules core (#155) — testée
// unitairement (les composants React ne sont pas couverts par vitest).

import type { ModulesSettings, ThemeCatalogEntry, ThemeSetting } from "./api";

/** Modules core activables, dans l'ordre d'affichage (Réglages → Modules). */
export const CORE_MODULES: { id: keyof ModulesSettings; label: string; desc: string }[] = [
  { id: "flow", label: "Flow", desc: "File de lecture continue façon Nova" },
  { id: "automix", label: "Automix", desc: "Enchaînement automatique battu (BPM)" },
  { id: "sing", label: "Sing", desc: "Mode karaoké (paroles synchronisées)" },
  { id: "cover_flow", label: "Cover Flow", desc: "Classipod / carrousel de pochettes" },
  { id: "ai_badge", label: "Badge IA", desc: "Badge « généré par IA » sur les pochettes" },
  { id: "rich_presence", label: "Rich Presence", desc: "Discord RPC — morceau en cours sur Discord" },
  { id: "offline", label: "Hors-ligne", desc: "Téléchargements pour écoute hors-ligne" },
];

/**
 * Filtre les entrées du catalogue de thèmes par recherche texte
 * (id, nom, description, auteurs, licence — insensible à la casse).
 */
export function filterThemes(entries: ThemeCatalogEntry[], query: string): ThemeCatalogEntry[] {
  const q = query.trim().toLowerCase();
  if (!q) return entries;
  return entries.filter((e) =>
    [e.id, e.name, e.description ?? "", e.license, ...e.authors]
      .join(" ")
      .toLowerCase()
      .includes(q),
  );
}

/** Valeur effective d'un réglage de thème : valeur stockée, sinon default du schéma, sinon "". */
export function themeSettingValue(
  setting: ThemeSetting,
  themeSettings: Record<string, string>,
): string {
  return themeSettings[setting.key] ?? setting.default ?? "";
}

/**
 * Variables CSS exposées pour le thème actif (#155) : chaque réglage du pack
 * devient `--ts-<clé>` ; la clé `accent` pilote aussi `--accent` (ex. accent
 * Classipod), prioritaire sur le réglage global le temps du thème actif.
 */
export function themeSettingsVars(
  themeSettings: Record<string, string>,
  accent: string,
): { vars: Record<string, string>; effectiveAccent: string } {
  const vars: Record<string, string> = {};
  let effectiveAccent = accent;
  for (const [k, v] of Object.entries(themeSettings)) {
    if (!k || !v) continue;
    vars[`--ts-${k}`] = v;
    if (k === "accent") effectiveAccent = v;
  }
  return { vars, effectiveAccent };
}
