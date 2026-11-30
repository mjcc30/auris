// Raccourcis clavier lecteur, façon Nova (#176) :
// Espace = lecture/pause, ←/→ = ±10 s, ↑/↓ = volume ±5 %, M = muet.

export type ShortcutAction =
  | { type: "toggle-play" }
  | { type: "seek"; delta: number }
  | { type: "volume"; delta: number }
  | { type: "mute" };

export const SEEK_STEP_SECS = 10;
export const VOLUME_STEP = 5;

/** Touche → action lecteur, ou null si la touche n'est pas un raccourci. */
export function playerShortcut(key: string): ShortcutAction | null {
  switch (key) {
    case " ":
      return { type: "toggle-play" };
    case "ArrowLeft":
      return { type: "seek", delta: -SEEK_STEP_SECS };
    case "ArrowRight":
      return { type: "seek", delta: SEEK_STEP_SECS };
    case "ArrowUp":
      return { type: "volume", delta: VOLUME_STEP };
    case "ArrowDown":
      return { type: "volume", delta: -VOLUME_STEP };
    case "m":
    case "M":
      return { type: "mute" };
    default:
      return null;
  }
}

/**
 * Cible éditable (champ de saisie, contenu éditable) : on n'y intercepte pas
 * les raccourcis, l'utilisateur est en train de taper.
 */
export function isEditableTarget(target: unknown): boolean {
  const el = target as { tagName?: unknown; isContentEditable?: unknown } | null;
  if (!el || typeof el.tagName !== "string") return false;
  const tag = el.tagName.toUpperCase();
  return el.isContentEditable === true || tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
}

/** Position après un seek relatif, bornée dans [0, durée] (durée inconnue = pas de borne haute). */
export function clampedSeek(pos: number, durationSecs: number, delta: number): number {
  const next = pos + delta;
  if (next < 0) return 0;
  if (durationSecs > 0 && next > durationSecs) return durationSecs;
  return next;
}

/** Volume après une variation relative, borné dans [0, max]. */
export function clampedVolume(volume: number, maxVolume: number, delta: number): number {
  const max = maxVolume > 0 ? maxVolume : 100;
  const next = volume + delta;
  if (next < 0) return 0;
  if (next > max) return max;
  return next;
}
