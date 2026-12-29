// check-mock-routes.mjs — safety net #371: fails when a route declared in
// crates/auris-web/src (any production file, see backend-routes.mjs) has no
// handler in ui/e2e/mock-server.mjs (the e2e mock covers 100% of the routes).
//
// Usage : node tools/check-mock-routes.mjs   (exit 1 + liste si des routes manquent)
// Lancé automatiquement avant `npm run test:e2e` (pretest:e2e dans ui/package.json).

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import { readBackendRoutes } from "./backend-routes.mjs";

const ROOT = join(fileURLToPath(new URL(".", import.meta.url)), "..");
const MOCK = readFileSync(join(ROOT, "ui/e2e/mock-server.mjs"), "utf8");

// Routes without a mock when the check started to read the whole crate (#621).
// This list only shrinks: an entry whose route is mocked or gone fails the
// check, and a new route gets a handler in the mock, never a line here.
const WITHOUT_MOCK = new Set([
  // modules the check did not read, called by the UI
  "POST /api/auth/login",
  "POST /api/auth/logout",
  "GET /api/camilla/status",
  "POST /api/camilla/profile",
  "POST /api/camilla/refresh",
  // second method of a chain (`get(a).post(b)`) the check did not read
  "POST /api/queue",
  "PATCH /api/sources/{id}",
  "POST /api/radios",
  "POST /api/packs/theme/{file}",
  "DELETE /api/packs/theme/{file}",
  "POST /api/packs/locale/{file}",
  "DELETE /api/packs/locale/{file}",
  "POST /api/playlists",
  "DELETE /api/playlists/{id}",
  "PATCH /api/playlists/{id}",
  "POST /api/shares",
  "POST /api/network/interfaces",
  "DELETE /api/remote-access/tailscale/serve",
  // command line of the server, never called by the UI
  "POST /api/server/stop",
  "POST /api/server/reload",
  // Volumio v1 compatibility, for other apps, never called by the UI
  "GET /api/v1/ping",
  "GET /api/v1/getState",
  "GET /api/v1/getQueue",
  "GET /api/v1/commands",
  "POST /api/v1/commands",
  "GET /api/v1/replaceAndPlay",
  "POST /api/v1/replaceAndPlay",
  "GET /api/v1/addToQueue",
  "GET /api/v1/getBrowseSources",
  "GET /api/v1/browse",
  "GET /api/v1/search",
]);

// --- 1. Backend routes ---
const backend = readBackendRoutes();
let m;

// --- 2. Handlers du mock ---
const mock = []; // { method, test: (samplePath) => bool, label }

// 2a. clés statiques de GET_ROUTES (GET exact)
const getRoutesBlock = MOCK.match(/const GET_ROUTES = \{([\s\S]*?)\n\};/);
if (getRoutesBlock) {
  const keyRe = /^\s*"(\/api[^"]*)":/gm;
  while ((m = keyRe.exec(getRoutesBlock[1]))) mock.push({ method: "GET", test: exact(m[1]), label: `GET_ROUTES ${m[1]}` });
}

// 2b. if (req.method === "X" && (path === "..." || path.startsWith("...") || /.../.test(path)))
//     on scanne les ~300 caractères après chaque `req.method === "X"` pour attraper
//     toutes les conditions path (y compris les || et les parenthèses).
const methodRe = /req\.method === "(\w+)"/g;
while ((m = methodRe.exec(MOCK))) {
  const method = m[1].toUpperCase();
  const body = MOCK.slice(m.index, m.index + 300);
  const condRe = /path === "([^"]+)"|path\.startsWith\("([^"]+)"\)|(\/.*?\/[a-z]*)\.test\(path\)/g;
  let c;
  while ((c = condRe.exec(body))) {
    if (c[1]) mock.push({ method, test: exact(c[1]), label: `${method} === ${c[1]}` });
    else if (c[2]) mock.push({ method, test: prefix(c[2]), label: `${method} startsWith ${c[2]}` });
    else if (c[3]) mock.push({ method, test: regexTest(c[3]), label: `${method} ${c[3]}.test(path)` });
  }
}
// variantes inversées : path === "..." && req.method === "X"
const revRe = /path (?:=== "([^"]+)"|\.startsWith\("([^"]+)"\)) && req\.method === "(\w+)"/g;
while ((m = revRe.exec(MOCK))) {
  const method = m[3].toUpperCase();
  if (m[1]) mock.push({ method, test: exact(m[1]), label: `${method} === ${m[1]} (inversé)` });
  else mock.push({ method, test: prefix(m[2]), label: `${method} startsWith ${m[2]} (inversé)` });
}

// --- helpers de matching ---
function escapeRe(s) { return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"); }
// path backend -> regex : {param} -> [^/]+
function backendRe(path) { return new RegExp("^" + path.split("/").map((s) => (s.startsWith("{") && s.endsWith("}") ? "[^/]+" : escapeRe(s))).join("/") + "$"); }
// path backend -> échantillon concret (pour tester les préfixes/regex du mock)
function sample(path) { return path.split("/").map((s) => (s.startsWith("{") && s.endsWith("}") ? "x1" : s)).join("/"); }
function exact(p) { const re = new RegExp("^" + escapeRe(p) + "$"); return (s) => re.test(s); }
function prefix(p) { const re = new RegExp("^" + escapeRe(p)); return (s) => re.test(s); }
function regexTest(literal) {
  let re;
  try { re = new RegExp(literal.replace(/^\/|\/$/g, "")); } catch { return () => false; }
  return (s) => re.test(s);
}

// --- 3. diff (on ne vérifie que les routes REST /api/* ; /ws, /dlna/*, /share/*,
//     le statique dist et socket.io sont hors périmètre du mock API) ---
const apiRoutes = backend.filter((r) => r.path.startsWith("/api/"));
const missing = [];
const stale = new Set(WITHOUT_MOCK);
const seen = new Set();
for (const r of apiRoutes) {
  const key = `${r.method} ${r.path}`;
  if (seen.has(key)) continue;
  seen.add(key);
  const s = sample(r.path);
  const covered = mock.some((h) => h.method === r.method && h.test(s));
  // un handler de méthode différente ne compte pas, sauf GET_ROUTES qui est GET-only
  if (covered) continue;
  if (WITHOUT_MOCK.has(key)) stale.delete(key);
  else missing.push(r);
}

console.log(`check-mock-routes: ${backend.length} routes backend dont ${apiRoutes.length} /api/* (${seen.size} uniques), ${mock.length} handlers mock, ${WITHOUT_MOCK.size} sans mock connues, ${missing.length} manquantes`);
for (const r of missing) console.log(`  MANQUE: ${r.method} ${r.path}`);
for (const key of stale) console.log(`  À RETIRER de WITHOUT_MOCK (mock présent ou route disparue) : ${key}`);
if (missing.length) {
  console.error(`check-mock-routes: ÉCHEC — ${missing.length} route(s) sans handler mock (voir ui/e2e/mock-server.mjs)`);
  process.exit(1);
}
if (stale.size) process.exit(1);
console.log("check-mock-routes: OK");
