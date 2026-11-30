// Actions rapides du panneau « Lecture en cours » (#175) — parité Nova #158 :
// 1 à 3 actions au choix, ordre personnalisable, persistance localStorage
// (par navigateur, comme « Lire dans ce navigateur » est spécifique au device).

export type QuickActionId = "share" | "add-playlist" | "play-here" | "record" | "karaoke";

export const QA_MAX = 3;
export const QA_MIN = 1;

/** Catalogue des actions disponibles (label = clé i18n fr, traduite au rendu). */
export const QUICK_ACTIONS: { id: QuickActionId; icon: string; label: string }[] = [
  { id: "share", icon: "share", label: "Partager le lien" },
  { id: "add-playlist", icon: "playlist", label: "Ajouter à une playlist" },
  { id: "play-here", icon: "cast", label: "Lecture dans ce navigateur" },
  { id: "record", icon: "record", label: "Enregistrer la radio" },
  { id: "karaoke", icon: "note", label: "Mode karaoké « Sing »" },
];

export const QA_DEFAULT: QuickActionId[] = ["share", "add-playlist", "karaoke"];

const KEY = "auris:quick-actions";
/** Événement dispatché quand la sélection change (App resynchronise le panneau NP). */
export const QA_EVENT = "auris:quick-actions";

const fallback = (): QuickActionId[] => [...QA_DEFAULT];

export function loadQuickActions(): QuickActionId[] {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return fallback();
    const arr = JSON.parse(raw);
    if (!Array.isArray(arr)) return fallback();
    const valid = [...new Set(arr.filter((x): x is QuickActionId => QUICK_ACTIONS.some((a) => a.id === x)))];
    if (!valid.length) return fallback();
    return valid.slice(0, QA_MAX);
  } catch {
    return fallback();
  }
}

export function saveQuickActions(ids: QuickActionId[]): QuickActionId[] {
  const clamped = ids.slice(0, QA_MAX);
  try {
    localStorage.setItem(KEY, JSON.stringify(clamped));
  } catch { /* stockage indisponible */ }
  window.dispatchEvent(new CustomEvent(QA_EVENT));
  return clamped;
}
