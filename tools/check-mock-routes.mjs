// check-mock-routes.mjs — filet de sécurité #371 : échoue si une route déclarée
// dans crates/auris-web/src/lib.rs n'a pas de handler correspondant dans
// ui/e2e/mock-server.mjs (le mock e2e doit couvrir 100 % des routes du backend).
//
// Usage : node tools/check-mock-routes.mjs   (exit 1 + liste si des routes manquent)
// Lancé automatiquement avant `npm run test:e2e` (pretest:e2e dans ui/package.json).

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

const ROOT = join(fileURLToPath(new URL(".", import.meta.url)), "..");
const LIB = readFileSync(join(ROOT, "crates/auris-web/src/lib.rs"), "utf8");
const MOCK = readFileSync(join(ROOT, "ui/e2e/mock-server.mjs"), "utf8");

// --- 1. Routes du backend : .route("/api/...", get|post|put|delete|patch(...)) ---
const backend = [];
const routeRe = /\.route\(\s*"([^"]+)"\s*,\s*(get|post|put|delete|patch)\s*\(/g;
let m;
while ((m = routeRe.exec(LIB))) backend.push({ method: m[2].toUpperCase(), path: m[1] });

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
const seen = new Set();
for (const r of apiRoutes) {
  const key = `${r.method} ${r.path}`;
  if (seen.has(key)) continue;
  seen.add(key);
  const s = sample(r.path);
  const covered = mock.some((h) => h.method === r.method && h.test(s));
  // un handler de méthode différente ne compte pas, sauf GET_ROUTES qui est GET-only
  if (!covered) missing.push(r);
}

console.log(`check-mock-routes: ${backend.length} routes backend dont ${apiRoutes.length} /api/* (${seen.size} uniques), ${mock.length} handlers mock, ${missing.length} manquantes`);
for (const r of missing) console.log(`  MANQUE: ${r.method} ${r.path}`);
if (missing.length) {
  console.error(`check-mock-routes: ÉCHEC — ${missing.length} route(s) sans handler mock (voir ui/e2e/mock-server.mjs)`);
  process.exit(1);
}
console.log("check-mock-routes: OK");
