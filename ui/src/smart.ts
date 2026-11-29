// Smart playlists (#98) : champs/opérateurs proposés et libellés (pur, testé).

import type { SmartField, SmartOp, SmartRules } from "./api";

export const SMART_FIELDS: [SmartField, string][] = [
  ["title", "Titre"], ["artist", "Artiste"], ["album", "Album"], ["album_artist", "Artiste de l'album"],
  ["genre", "Genre"], ["year", "Année"], ["duration_secs", "Durée (secondes)"], ["track_number", "N° de piste"],
  ["format", "Format"], ["bit_depth", "Profondeur (bits)"], ["sample_rate", "Fréquence (Hz)"],
  ["source", "Source"], ["has_cover", "A une pochette"],
];
export const SMART_OPS: [SmartOp, string][] = [
  ["eq", "est"], ["ne", "n'est pas"], ["contains", "contient"],
  ["gt", "est >"], ["lt", "est <"], ["gte", "est ≥"], ["lte", "est ≤"],
];
export const SMART_NUMERIC: SmartField[] = ["year", "duration_secs", "track_number", "bit_depth", "sample_rate"];

export function smartFieldLabel(f: SmartField): string {
  return SMART_FIELDS.find(([k]) => k === f)?.[1] ?? f;
}
export function smartOpLabel(o: SmartOp): string {
  return SMART_OPS.find(([k]) => k === o)?.[1] ?? o;
}
/** Résumé lisible des règles d'une smart playlist (#98). */
export function smartRulesSummary(r: SmartRules): string {
  const parts = r.rules.map((rule) => `${smartFieldLabel(rule.field)} ${smartOpLabel(rule.op)} ${String(rule.value)}`);
  let s = parts.join(r.match_all ? " ET " : " OU ");
  if (r.sort) s += ` · tri ${smartFieldLabel(r.sort.field)}${r.sort.desc ? " ↓" : " ↑"}`;
  if (r.limit != null) s += ` · limite ${r.limit}`;
  return s;
}
