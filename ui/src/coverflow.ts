// Helpers purs du Cover Flow (#118) : géométrie des pochettes autour du centre.

export interface FlowStyle {
  transform: string;
  opacity: number;
  zIndex: number;
}

/** Pochettes visibles de chaque côté du centre. */
export const CF_VISIBLE = 4;
/** Décalage horizontal entre deux rangs, en px. */
export const CF_STEP = 110;
/** Facteur d'échelle entre deux rangs. */
export const CF_SCALE_STEP = 0.82;

/** Distance signée entre l'index `i` et le centre `cur` (0 = centré). */
export function offsetOf(i: number, cur: number): number {
  return i - cur;
}

/** Style CSS d'une pochette à l'index `i` pour le centre `cur`. */
export function flowStyle(i: number, cur: number, visible = CF_VISIBLE): FlowStyle {
  const d = offsetOf(i, cur);
  const ad = Math.abs(d);
  if (ad > visible) {
    const x = Math.sign(d) * (visible + 1) * CF_STEP;
    return { transform: `translateX(${x}px) scale(0.4) rotateY(${Math.sign(d) * -60}deg)`, opacity: 0, zIndex: 0 };
  }
  const scale = Math.pow(CF_SCALE_STEP, ad);
  const x = d * CF_STEP * (ad > 0 ? 0.92 : 1);
  return {
    transform: `translateX(${x}px) scale(${scale}) rotateY(${d * -28}deg)`,
    // #481 : opacity minimale 0.55 pour garder le titre lisible (contraste AA même atténué)
    opacity: ad === 0 ? 1 : Math.max(0.55, 1 - ad * 0.18),
    zIndex: 100 - ad,
  };
}

export interface FlowAlbum {
  key: string;
  title: string;
  artist: string;
  trackId: string | null;
}

/** Historique aplati en albums uniques (par titre d'album), ordre du plus récent. */
export function uniqueAlbums<T extends { album: string; title: string; artist: string; id: string }>(
  history: T[],
): FlowAlbum[] {
  const seen = new Set<string>();
  const out: FlowAlbum[] = [];
  for (const tr of history) {
    const key = tr.album || tr.title;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ key, title: tr.album || tr.title, artist: tr.artist, trackId: tr.id });
  }
  return out;
}
