// Scan progress helpers (#319): normalisation de la phase et pourcentage
// pour la barre de progression de la vue Bibliothèque.

export interface ScanStatusLike {
  running: boolean;
  phase?: string;
  scanned: number;
  total: number;
  added: number;
  errors: number;
  current?: string | null;
}

export type ScanPhaseKind = "idle" | "collect" | "probe" | "done";

export function scanPhaseKind(st: { phase?: string }): ScanPhaseKind {
  switch (st.phase) {
    case "collect":
      return "collect";
    case "probe":
      return "probe";
    case "done":
      return "done";
    default:
      return "idle";
  }
}

/**
 * Progression 0..100 basée sur scanned/total.
 * Retourne null quand indéterminée (phase collect sans total encore connu).
 */
export function scanPct(st: ScanStatusLike): number | null {
  if (!st.total || st.total <= 0) return null;
  const pct = Math.round((st.scanned / st.total) * 100);
  return Math.min(100, Math.max(0, pct));
}
