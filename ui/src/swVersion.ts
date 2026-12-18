/** Placeholder in public/sw.js stamped at build time by vite.config.ts (#562). */
export const SW_VERSION_TOKEN = "__AURIS_SW_VERSION__";

/** Deterministic 12-hex content hash of index.html for the SW shell cache name. */
export function stampSwVersion(swSource: string, indexHtml: string): string {
  // Dual 32-bit FNV-1a (12 hex chars) — pure ES2020 with zero runtime dependencies.
  let h1 = 0x811c9dc5;
  let h2 = 0x01000193;
  for (let i = 0; i < indexHtml.length; i++) {
    const c = indexHtml.charCodeAt(i);
    h1 = Math.imul(h1 ^ c, 0x01000193) >>> 0;
    h2 = Math.imul(h2 ^ (c + i), 0x85ebca6b) >>> 0;
  }
  const tag = (h1.toString(16).padStart(8, "0") + h2.toString(16).padStart(8, "0")).slice(0, 12);
  return swSource.split(SW_VERSION_TOKEN).join(tag);
}
