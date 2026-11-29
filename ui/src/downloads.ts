// Logique pure de la vue Téléchargements (#116) — testée unitairement
// (les composants React ne sont pas couverts par les tests vitest).

import type { DownloadJobStatus } from "./api";

export const STATUS_LABEL: Record<DownloadJobStatus, string> = {
  queued: "En attente",
  active: "Téléchargement…",
  paused: "En pause",
  done: "Terminé",
  error: "Erreur",
  cancelled: "Annulé",
};

export type DownloadAction = "pause" | "resume" | "retry" | "cancel";

export const ACTION_LABEL: Record<DownloadAction, string> = {
  pause: "Mettre en pause",
  resume: "Reprendre",
  retry: "Réessayer",
  cancel: "Annuler",
};

export const ACTION_ICON: Record<DownloadAction, string> = {
  pause: "pause",
  resume: "play",
  retry: "refresh",
  cancel: "close",
};

/** Actions disponibles pour un job selon son statut. */
export function actionsForStatus(s: DownloadJobStatus): DownloadAction[] {
  switch (s) {
    case "active":
    case "queued":
      return ["pause", "cancel"];
    case "paused":
      return ["resume", "cancel"];
    case "error":
      return ["retry"];
    case "done":
    case "cancelled":
      return [];
  }
}

/** Vrai si le job peut être supprimé de la liste (pas en cours). */
export function canDelete(s: DownloadJobStatus): boolean {
  return s !== "active" && s !== "queued";
}

/** Pourcentage borné 0-100 pour la barre de progression. */
export function progressPct(p: number | null): number {
  if (p == null || !isFinite(p)) return 0;
  return Math.min(100, Math.max(0, p));
}
