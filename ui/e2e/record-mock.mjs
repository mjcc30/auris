#!/usr/bin/env node
// Enregistre les réponses du mock e2e en fichiers JSON statiques pour le mode
// démo des previews Pages (#480) : la preview n'a pas de backend, elle rejoue
// ces réponses via ui/src/demo.ts (`__demo__/manifest.json`).
//
// Usage : node e2e/record-mock.mjs --dist dist [--port 4199]
//   1. spawne e2e/mock-server.mjs, réinitialise l'état (reset + sources démo)
//   2. photographie toutes les routes /api/* de crates/auris-web/src/lib.rs
//      (GET d'abord, puis mutations avec body "{}"), sauf les routes binaires
//      (pochettes/logs/backup : servies en placeholder PNG par demo.ts)
//   3. ajoute des recherches démo (/api/library/search?q=metallica, donna, vide)
//   4. écrit dist/__demo__/manifest.json + dist/__demo__/<METHOD>_<path>.json
//
// Les fonctions pures (backendRoutes, samplePath, recordFileName, isBinaryPath)
// sont exportées et testées par ui/tests/record-mock.test.mjs.

import { spawn } from "node:child_process";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, "..", "..");

// --- fonctions pures (testées) ---

/** Parse les routes déclarées dans lib.rs : [{method, path}] (comme check-mock-routes). */
export function backendRoutes(libSource) {
  const routes = [];
  const routeRe = /\.route\(\s*"([^"]+)"\s*,\s*(get|post|put|delete|patch)\s*\(/g;
  let m;
  while ((m = routeRe.exec(libSource))) routes.push({ method: m[2].toUpperCase(), path: m[1] });
  return routes;
}

/** Remplace les {param} d'un template de route par des id réels du mock.
 *  L'indice se lit sur le chemin complet (ex. /api/library/albums/{id} -> albumId). */
export function samplePath(tpl, ctx = {}) {
  let hint = null;
  if (tpl.includes("/albums/") || tpl.includes("album_image")) hint = ctx.albumId ?? "x1";
  else if (tpl.includes("/cover/") || tpl.includes("/tracks/")) hint = ctx.trackId ?? "x1";
  else if (tpl.includes("/playlists/")) hint = ctx.playlistId ?? "x1";
  else if (tpl.includes("/radios/")) hint = ctx.radioId ?? "r1";
  else if (tpl.includes("/artists/") || tpl.includes("/artist")) hint = ctx.artistId ?? "a1";
  else if (tpl.includes("/sources/")) hint = ctx.sourceId ?? "mock-local";
  else if (tpl.includes("theme") || tpl.includes("pack")) hint = "dark";
  else if (tpl.includes("locale") || tpl.includes("lang")) hint = "fr";
  return tpl
    .split("/")
    .map((seg) => (seg.startsWith("{") && seg.endsWith("}") ? (hint ?? "x1") : seg))
    .join("/");
}

/** Nom de fichier d'enregistrement pour une clé "METHOD /path?query". */
export function recordFileName(method, path) {
  return `${method}_` + path.replace(/[^a-zA-Z0-9]+/g, "_").replace(/^_+|_+$/g, "") + ".json";
}

export function routeKey(method, path) {
  return `${method} ${path}`;
}

/** Routes binaires (ou non JSON) : non enregistrées, servies en placeholder par demo.ts. */
export function isBinaryPath(path) {
  return /\/(cover|album_image|artist_image|image|logs|backup|restore)(\/|$|\?)/.test(path.split("?")[0]);
}

/** Recherches démo enregistrées en plus des routes du backend. */
export const EXTRA_GETS = [
  "/api/library/search?q=metallica",
  "/api/library/search?q=donna",
  "/api/library/search?q=",
];

// --- recording ---

function argValue(args, flag, fallback) {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : fallback;
}

async function post(base, path, body) {
  const res = await fetch(`${base}${path}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body ?? {}),
  });
  if (!res.ok) throw new Error(`POST ${path} -> ${res.status}`);
}

async function waitServer(base, timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    try {
      const res = await fetch(`${base}/api/state`);
      if (res.ok) return;
    } catch { /* pas encore prêt */ }
    if (Date.now() > deadline) throw new Error("mock-server indisponible");
    await new Promise((r) => setTimeout(r, 250));
  }
}

async function firstId(base, path, fallback) {
  try {
    const j = await fetch(`${base}${path}`).then((r) => r.json());
    const arr = Array.isArray(j) ? j : j?.items ?? [];
    return arr[0]?.id ?? fallback;
  } catch {
    return fallback;
  }
}

async function main() {
  const args = process.argv.slice(2);
  const dist = argValue(args, "--dist", "dist");
  const port = Number(argValue(args, "--port", "4199"));
  const base = `http://127.0.0.1:${port}`;
  const outDir = join(dist, "__demo__");

  const server = spawn(process.execPath, [join(HERE, "mock-server.mjs")], {
    env: { ...process.env, PORT: String(port) },
    stdio: ["ignore", "pipe", "inherit"],
  });
  server.stdout.on("data", () => {});

  try {
    await waitServer(base);
    await post(base, "/api/__test/reset");
    await post(base, "/api/__test/mock-sources", {
      sources: [
        { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
        { id: "mock-archive", name: "archive.org", enabled: true, kind: "http" },
        { id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" },
      ],
      health: {},
    });

    // contexte d'échantillonnage : vrais id du mock pour les routes paramétrées
    const ctx = {
      albumId: await firstId(base, "/api/library/albums", "x1"),
      trackId: await firstId(base, "/api/library/tracks", "x1"),
      playlistId: await firstId(base, "/api/playlists", "x1"),
      sourceId: "mock-local",
    };

    const lib = await readFile(join(ROOT, "crates", "auris-web", "src", "lib.rs"), "utf8");
    const routes = backendRoutes(lib).filter((r) => r.path.startsWith("/api/"));

    const manifest = {};
    await mkdir(outDir, { recursive: true });

    const record = async (method, path, init) => {
      if (method === "GET" && isBinaryPath(path)) return; // placeholder demo.ts
      const key = routeKey(method, path);
      if (manifest[key]) return;
      const res = await fetch(`${base}${path}`, init);
      const contentType = res.headers.get("content-type") ?? "";
      const body = await res.text();
      if (contentType.includes("json") || !contentType) {
        const file = recordFileName(method, path);
        await writeFile(join(outDir, file), JSON.stringify({ status: res.status, contentType: contentType || "application/json", body }));
        manifest[key] = file;
      }
      // non-JSON (hors binaires déjà exclues) : ignorée, demo.ts servira le fallback
    };

    // GET du backend d'abord (état vierge), recherches démo, puis mutations en dernier.
    for (const r of routes.filter((r) => r.method === "GET")) await record("GET", samplePath(r.path, ctx));
    for (const p of EXTRA_GETS) await record("GET", p);
    for (const r of routes.filter((r) => r.method !== "GET")) {
      await record(r.method, samplePath(r.path, ctx), {
        method: r.method,
        headers: { "content-type": "application/json" },
        body: "{}",
      });
    }

    // PNG placeholder statique pour les <img src> de pochettes en mode démo
    // (les covers ne passent pas par fetch -> non rejouables via le manifest).
    const png = await fetch(`${base}/api/library/cover/__placeholder`).then((r) => r.arrayBuffer());
    await writeFile(join(outDir, "cover.png"), Buffer.from(png));

    await writeFile(join(outDir, "manifest.json"), JSON.stringify(manifest, null, 2) + "\n");
    console.log(`record-mock: ${Object.keys(manifest).length} réponses enregistrées dans ${outDir}`);
  } finally {
    server.kill();
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((err) => {
    console.error(err);
    process.exit(2);
  });
}
