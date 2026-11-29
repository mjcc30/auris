// Logique pure de la file d'attente, extraite de App.tsx pour être testée unitairement.
// Aucun import runtime : uniquement des types, donc chargable en environnement node.

import type { Track } from "./api";

/** Nombre de titres restant après la piste en cours (index 0-based). */
export function queueRemaining(queue: Track[], index: number): number {
  return queue.length - (index + 1);
}

export interface AutoMixInput {
  autoMix: boolean;
  current: Track | null | undefined;
  isLive: boolean | null | undefined;
  queue: Track[];
  queueIndex: number;
  lastMixId: string | null;
}

/**
 * Décide si l'effet « Mix auto » (#106) doit compléter la file maintenant :
 * activé + piste en cours + pas un flux live + ≤ 1 titre restant + pas déjà mixé pour cette piste.
 */
export function shouldAutoMix(input: AutoMixInput): boolean {
  const cur = input.current;
  if (!input.autoMix || !cur || input.isLive) return false;
  if (queueRemaining(input.queue, input.queueIndex) > 1) return false;
  if (input.lastMixId === cur.id) return false;
  return true;
}

/// URIs à ajouter en file depuis un résultat d'Instant Mix : non vides, hors piste en cours.
export function autoMixUris(tracks: Track[], currentUri: string | undefined): string[] {
  return tracks.map((x) => x.uri).filter((u): u is string => !!u && u !== currentUri);
}

/// « Lire à partir d'ici » : la file tronquée au rang cliqué.
export function playFromIndex(queue: Track[], index: number): Track[] {
  return queue.slice(index);
}
