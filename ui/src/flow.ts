// Flow (#120) : logique pure testée (rafraîchissement horaire de la file infinie).

/** Refresh de la file Flow toutes les heures quand la lecture est active. */
export const FLOW_REFRESH_MS = 60 * 60 * 1000;
/** Taille minimale d'une file Flow générée. */
export const FLOW_MIN_TRACKS = 20;
/** Intervalle de vérification côté UI (1 min). */
export const FLOW_TICK_MS = 60 * 1000;

/**
 * Vrai si le Flow doit être re-généré maintenant : actif, lecture en cours,
 * et dernière génération il y a plus d'une heure. Ne démarre jamais rien tout seul.
 */
export function shouldRefreshFlow(opts: {
  active: boolean;
  playing: boolean;
  generatedAt: number | null; // timestamp Unix (s)
  now: number; // ms
}): boolean {
  const { active, playing, generatedAt, now } = opts;
  if (!active || !playing || generatedAt == null || generatedAt <= 0) return false;
  return now - generatedAt * 1000 >= FLOW_REFRESH_MS;
}
