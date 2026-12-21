// #832 : menu « Choisir une autre vidéo » — logique pure d'affichage des
// copies candidates d'un titre Spotify (GET /api/spotify/candidates).
// Aucun import runtime : testable sous node.

import type { MatchCandidate } from "./api";

/** Duration gap shown next to each copy: "+17s", "-3s", "±0s",
 *  empty string when the gap is unknown. */
export function formatDurationGap(gapSecs: number | null | undefined): string {
  if (gapSecs == null || !isFinite(gapSecs)) return "";
  const s = Math.round(gapSecs);
  if (s === 0) return "±0s";
  return s > 0 ? `+${s}s` : `-${Math.abs(s)}s`;
}

/** Vrai si l'utilisateur a choisi une copie pour ce titre
 *  (le menu propose alors « Oublier ce choix »). */
export function hasChosenCopy(candidates: MatchCandidate[]): boolean {
  return candidates.some((c) => c.chosen);
}
