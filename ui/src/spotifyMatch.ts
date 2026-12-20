// #832 : menu « Choisir une autre vidéo » — logique pure d'affichage des
// copies candidates d'un titre Spotify (GET /api/spotify/candidates).
// Aucun import runtime : testable sous node.

import type { MatchCandidate } from "./api";

/** Écart de durée affiché à côté de chaque copie : « +17 s », « -3 s », « ±0 s »,
 *  chaîne vide quand l'écart est inconnu. */
export function formatDurationGap(gapSecs: number | null | undefined): string {
  if (gapSecs == null || !isFinite(gapSecs)) return "";
  const s = Math.round(gapSecs);
  if (s === 0) return "±0 s";
  return s > 0 ? `+${s} s` : `-${Math.abs(s)} s`;
}

/** Vrai si l'utilisateur a choisi une copie pour ce titre
 *  (le menu propose alors « Oublier ce choix »). */
export function hasChosenCopy(candidates: MatchCandidate[]): boolean {
  return candidates.some((c) => c.chosen);
}
