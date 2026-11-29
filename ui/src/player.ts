// Logique pure du lecteur, extraite de App.tsx pour être testée unitairement (vitest).
// Aucun import runtime : uniquement des types, donc chargable en environnement node.

import type { AudioFormat, PlayerState } from "./api";

/// Durée longue façon Volumio collectionstats : « 1220:17:22 » (h:mm:ss).
export function fmtPlaytime(secs: number): string {
  if (!isFinite(secs) || secs < 0) secs = 0;
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = Math.floor(secs % 60);
  return `${h}:${m.toString().padStart(2, "0")}:${s.toString().padStart(2, "0")}`;
}

/// Badge format audio : « flac · 96.0k · 24b · 2ch », « DSD128 · 2 ch »…
export function fmtFormat(f: AudioFormat): string {
  if (f.kind === "dsd") {
    const mult = f.sample_rate && f.sample_rate % 44100 === 0 ? f.sample_rate / 44100 : 0;
    return `DSD${64 * mult} · ${f.channels ?? 2} ch`;
  }
  const sr = f.sample_rate ? `${(f.sample_rate / 1000).toFixed(1)}k` : "";
  const bits = f.bits ? `${f.bits}b` : "";
  const ch = f.channels ? `${f.channels}ch` : "";
  return [f.kind, sr, bits, ch].filter(Boolean).join(" · ");
}

/// Cycle du bouton répéter : off → all → one → off.
export function nextRepeatMode(mode: PlayerState["repeat"]): PlayerState["repeat"] {
  return mode === "off" ? "all" : mode === "all" ? "one" : "off";
}

/// Titre affiché : sur un flux live, le StreamTitle ICY remplace le titre de la piste.
export function liveOverride(isLive: boolean | null | undefined, streamTitle: string | null | undefined, fallback: string): string {
  return isLive && streamTitle ? streamTitle : fallback;
}

/// Progression en % clampée [0, 100] ; 0 si durée inconnue ou flux live.
export function progressPct(positionSecs: number, durationSecs: number, isLive?: boolean): number {
  if (isLive || !isFinite(durationSecs) || durationSecs <= 0) return 0;
  return Math.min(100, Math.max(0, (positionSecs / durationSecs) * 100));
}
