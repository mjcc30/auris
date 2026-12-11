// Mode démo statique (#480) — preview GitHub Pages de l'UI sans backend Rust.
// Build preview : VITE_DEMO=1 VITE_BASE=/auris/pr/<n>/ npm run build
//
// - Les réponses /api/* sont rejouées depuis `__demo__/manifest.json`, généré
//   à la build par ui/e2e/record-mock.mjs (qui photographie le mock e2e).
// - Les pochettes non enregistrées reçoivent un PNG 1x1 transparent (comme le
//   mock e2e) : l'UI affiche alors son icône de secours sur le fond de cover.
// - Les mutations (POST/PUT/DELETE) répondent 200 {} : la preview est en
//   lecture seule, la lecture est no-op.
// - Hors build démo (isDemo() === false), tout passe par le fetch réseau réel.

export function isDemo(): boolean {
  return import.meta.env.VITE_DEMO === "1";
}

type Manifest = Record<string, string>; // "GET /api/state" -> "GET_api_state.json"
type Recording = { status: number; contentType: string; body: string };

let manifestCache: Promise<Manifest> | null = null;

function loadManifest(): Promise<Manifest> {
  if (!manifestCache) {
    const base = import.meta.env.BASE_URL ?? "/";
    manifestCache = fetch(`${base}__demo__/manifest.json`)
      .then((r) => (r.ok ? (r.json() as Promise<Manifest>) : {}))
      .catch(() => ({}));
  }
  return manifestCache;
}

/** Test uniquement : remet le cache du manifest à zéro entre deux tests. */
export function __clearDemoManifestCache(): void {
  manifestCache = null;
}

// PNG 1x1 transparent (identique au placeholder servi par le mock e2e).
const PLACEHOLDER_PNG_B64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

export function isCoverPath(path: string): boolean {
  return /\/(cover|album_image|artist_image|image)(\/|$|\?)/.test(path);
}

function placeholderPng(): Response {
  const bin = atob(PLACEHOLDER_PNG_B64);
  const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
  return new Response(bytes, { status: 200, headers: { "content-type": "image/png" } });
}

export async function demoFetch(path: string, init?: RequestInit): Promise<Response> {
  const method = (init?.method ?? "GET").toUpperCase();
  const pathname = path.split("?")[0];
  const m = await loadManifest();
  // 1. clé exacte (avec query string) 2. route sans query
  const file = m[`${method} ${path}`] ?? m[`${method} ${pathname}`];
  if (file) {
    const base = import.meta.env.BASE_URL ?? "/";
    const rec = (await fetch(`${base}__demo__/${file}`).then((r) => r.json())) as Recording;
    const headers = { "content-type": rec.contentType || "application/json" };
    if (!rec.body || rec.status === 204 || rec.status === 304) {
      return new Response(null, { status: rec.status, headers });
    }
    return new Response(rec.body, { status: rec.status, headers });
  }
  if (method === "GET" && isCoverPath(pathname)) return placeholderPng();
  if (method !== "GET") {
    return new Response("{}", { status: 200, headers: { "content-type": "application/json" } });
  }
  return new Response(JSON.stringify({ error: `demo: ${method} ${pathname} non enregistré` }), {
    status: 404,
    headers: { "content-type": "application/json" },
  });
}
