// Logique pure du lecteur, extraite de App.tsx pour être testée unitairement (vitest).
// Aucun import runtime : uniquement des types, donc chargable en environnement node.

import { api, type AudioFormat, type PlayerState, type Track } from "./api";

/// Durée longue façon Volumio collectionstats : « 1220:17:22 » (h:mm:ss).
export function fmtPlaytime(secs: number): string {
  if (!isFinite(secs) || secs < 0) secs = 0;
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = Math.floor(secs % 60);
  return `${h}:${m.toString().padStart(2, "0")}:${s.toString().padStart(2, "0")}`;
}

/// Lossless PCM codecs with a bit depth (#1209), the same list as `bit_depth`
/// in crates/auris-web/src/subsonic/serialize.rs. For a lossy codec (mp3, aac,
/// ogg, opus, wma…) the bits on screen are what the decoder outputs, not a
/// property of the format.
const LOSSLESS_CODECS = ["flac", "alac", "wav", "aiff", "ape", "wv"];

/// #1209: codecs whose label keeps the bits — no codec (« »), « other », or a
/// lossless one; a lossy named codec has no bit depth of its own.
const BITS_LABEL_CODECS = ["", "other", ...LOSSLESS_CODECS];

/// Whether a codec has a bit depth (#1209): the lossless PCM codecs only.
/// No codec or « other »: false — callers keep today's display for those.
export function hasBitDepth(codec: string | null | undefined): boolean {
  return LOSSLESS_CODECS.includes(codec ?? "");
}

/// Badge format audio : « FLAC · 24 bits / 96 kHz » avec codec, sinon « pcm · 96.0k · 24b · 2ch », « DSD128 · 2 ch »…
export function fmtFormat(f: AudioFormat): string {
  if (f.kind === "codec") {
    // Variante « codec » (#833) : codec connu sans ouvrir le flux (extrait
    // Deezer mp3, fichier archive.org jugé par son extension). On affiche le
    // codec seul — jamais de badge vide ni le littéral « codec ».
    return f.codec ? f.codec.toUpperCase() : "—";
  }
  if (f.kind === "dsd") {
    // sample_rate is the DSD rate in Hz: 2822400 = 64 x 44.1 kHz = DSD64.
    const mult = f.sample_rate && f.sample_rate % 44100 === 0 ? f.sample_rate / 44100 : 0;
    return `DSD${mult || ""} · ${f.channels ?? 2} ch`;
  }
  if (f.codec && f.codec !== "other" && f.bits && f.sample_rate) {
    // « FLAC · 24 bits / 96 kHz » (#727) ; a lossy codec has no bit depth,
    // the codec and the sample rate are enough (#1209)
    const khz = (f.sample_rate / 1000).toFixed(1).replace(/\.0$/, "");
    return hasBitDepth(f.codec)
      ? `${f.codec.toUpperCase()} · ${f.bits} bits / ${khz} kHz`
      : `${f.codec.toUpperCase()} · ${khz} kHz`;
  }
  const sr = f.sample_rate ? `${(f.sample_rate / 1000).toFixed(1)}k` : "";
  const bits = f.bits ? `${f.bits}b` : "";
  const ch = f.channels ? `${f.channels}ch` : "";
  return [f.kind, sr, bits, ch].filter(Boolean).join(" · ");
}

/** Format column of a « Sources externes » search row (#1209). Lossless or
 * unknown codec: bits and rate, as before. A lossy codec has no bit depth,
 * so its fmtFormat label (« AAC · 44.1 kHz ») replaces « Piste ». No format,
 * DSD or codec-only entry: null, the row keeps « Piste » as before. */
export function searchRowFormat(f: AudioFormat | null | undefined): string | null {
  if (!f || f.kind !== "pcm") return null;
  if (BITS_LABEL_CODECS.includes(f.codec ?? "")) {
    return `${f.bits} bits / ${Math.round((f.sample_rate ?? 0) / 1000)} kHz`;
  }
  return fmtFormat(f);
}

/// Débit PCM réel décodé, « honest lossless » (#123) :
/// « 4608 kbps (FLAC 96 kHz/24 bits) », « 1411 kbps (FLAC 44.1 kHz/16 bits) » ;
/// pour le DSD, l'équivalent kbps : « 5645 kbps (DSD64) ».
export function fmtPcmKbps(f: AudioFormat | null | undefined): string | null {
  if (!f || !f.sample_rate) return null;
  const ch = f.channels ?? 2;
  if (f.kind === "dsd") {
    // sample_rate DSD en Hz (44100*64*n) : DSD64 -> 2822400 Hz
    const mult = Math.round(f.sample_rate / 44100);
    const kbps = Math.round((f.sample_rate * ch) / 1000);
    return mult > 0 ? `${kbps} kbps (DSD${mult})` : `${kbps} kbps (DSD)`;
  }
  if (!f.bits) return null;
  // a lossy codec has no bit depth: the decoded PCM rate says nothing about
  // the format, so no « honest lossless » figure for it (#1209)
  if (!BITS_LABEL_CODECS.includes(f.codec ?? "")) return null;
  const kbps = Math.round((f.sample_rate * f.bits * ch) / 1000);
  const khz = (f.sample_rate / 1000).toFixed(1).replace(/\.0$/, "");
  return `${kbps} kbps (${f.kind.toUpperCase()} ${khz} kHz/${f.bits} bits)`;
}

/// Album affiché dans les tableaux : « — » quand il est vide, absent ou
/// resté au défaut « Album inconnu » du serveur (#833).
export function fmtAlbum(album: string | null | undefined): string {
  return !album || album === "Album inconnu" ? "—" : album;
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

/** Cover of a track (#714): remote art carried by the track itself (#870,
 * Spotify links read on open.spotify.com), else embedded art, else the
 * source's own (cloud catalogues). */
export function trackCover(t: Pick<Track, "id" | "uri" | "has_cover" | "cover_url">): string | null {
  if (t.cover_url) return t.cover_url;
  if (t.has_cover) return api.coverUrl(t.id);
  return t.uri.startsWith("src://") ? `/api/browse/cover?uri=${encodeURIComponent(t.uri)}` : null;
}
