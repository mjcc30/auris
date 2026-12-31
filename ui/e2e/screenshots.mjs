// Screenshots des vues clés de l'UI pour les PR visuelles (#322).
// Réutilise le backend mock des e2e (e2e/mock-server.mjs) : aucune source audio,
// aucun binaire Rust requis. Les PNG produits sont poussés sur la branche
// `pr-screenshots` par .github/workflows/pr-screenshots.yml, qui les pousse en
// `pr-<n>/before/` (build de main) et `pr-<n>/after/` (build de la PR) et commente
// la PR avec un tableau avant/après (liens raw.githubusercontent.com).
//
// Usage : node ui/e2e/screenshots.mjs --out /tmp/pr-shots [--port 4173] [--issue 314]
// `--issue N` ajoute, si un scénario existe pour l'issue, une capture
// `issue-<N>.png` qui illustre le problème résolu (avant = main, après = PR).
// Les vues standard restent : home, browse, browse-source, sources, queue,
// radios, settings.

import { spawn } from "node:child_process";
import { mkdir } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

import { chromium } from "@playwright/test";
import { buildScenarios } from "./screenshots-scenarios.mjs";

const args = process.argv.slice(2);
function argValue(flag, fallback) {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : fallback;
}
const OUT = argValue("--out", "/tmp/pr-shots");
const PORT = Number(argValue("--port", "4173"));
const ISSUE = argValue("--issue", "");
const BASE = `http://127.0.0.1:${PORT}`;

// Jeu de sources représentatif : une OK locale, un NAS HS, un cloud OK non
// connecté (OAuth), un cloud HS (binaire manquant) — comme les captures réelles.
const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "mock-nas", name: "musique", enabled: true, kind: "smb", host: "192.0.2.129", path: "musique" },
  { id: "mock-deezer", name: "Deezer extraits 30s", enabled: true, kind: "deezer" },
  { id: "mock-tidal", name: "tidal", enabled: true, kind: "tidal", host: "192.0.2.129" },
  { id: "mock-youtube", name: "youtube", enabled: true, kind: "youtube" },
];
const HEALTH = {
  "mock-local": { source_id: "mock-local", ok: true, latency_ms: 4, bytes_read: 0, detail: "", checked_at: 0 },
  "mock-nas": { source_id: "mock-nas", ok: false, latency_ms: null, bytes_read: null, detail: "hôte injoignable 192.0.2.129:445", checked_at: 0 },
  "mock-deezer": { source_id: "mock-deezer", ok: true, latency_ms: 112, bytes_read: 0, detail: "", checked_at: 0 },
  "mock-tidal": { source_id: "mock-tidal", ok: true, latency_ms: 98, bytes_read: 0, detail: "", checked_at: 0 },
  "mock-youtube": { source_id: "mock-youtube", ok: false, latency_ms: null, bytes_read: null, detail: "binaire yt-dlp introuvable", checked_at: 0 },
};

async function post(path, body) {
  const res = await fetch(`${BASE}${path}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body ?? {}),
  });
  if (!res.ok) throw new Error(`POST ${path} -> ${res.status}`);
}

async function waitServer(timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    try {
      const res = await fetch(`${BASE}/api/state`);
      if (res.ok) return;
    } catch { /* serveur pas encore prêt */ }
    if (Date.now() > deadline) throw new Error("mock-server indisponible");
    await new Promise((r) => setTimeout(r, 250));
  }
}

const SCENARIOS = buildScenarios({ BASE, OUT, post, openHome });

// #1133: a phone and long titles, after a swipe to the side. Before, the queue and the home page
// slide and the band behind the title stops short of the edges; after, nothing moves.
// issue-1133-queue.png is the queue; issue-1133.png the home page, on its top tracks.
SCENARIOS[1133] = async (page) => {
  const title = "The Very Long Title Of A Symphonic Movement That Nobody Ever Shortened (Remastered Anniversary Edition)";
  const track = { id: "l1", title, artist: "The Philharmonic Orchestra Of The Extraordinarily Long Names", album: title, uri: "auris://local/l1", source_id: "mock-local", duration_secs: 4000, has_cover: false };
  await page.setViewportSize({ width: 360, height: 780 });
  await post("/api/__test/reset");
  await post("/api/queue/clear");
  for (const n of [1, 2, 3]) await post("/api/queue/add", { uri: `auris://local/l${n}`, title: `${title} ${n}` });
  await page.route("**/api/listens/stats*", (route) => route.fulfill({
    json: { period: "30d", total: 3, top_tracks: [{ ...track, count: 12 }], top_artists: [{ name: track.artist, count: 12 }], top_albums: [{ title, artist: track.artist, count: 12 }] },
  }));
  await page.goto(BASE + "/", { waitUntil: "networkidle" });
  const swipe = (top) => page.locator("main.content").evaluate((c, y) => c.scrollTo(150, y), top);
  await page.locator(".tab-item", { hasText: "File d'attente" }).click();
  await page.locator("table.tracks tbody tr").first().waitFor();
  await swipe(60);
  await page.waitForTimeout(500);
  await page.screenshot({ path: join(OUT, "issue-1133-queue.png") });
  await page.locator(".tab-item", { hasText: "Accueil" }).click();
  await page.locator(".stat-row").first().waitFor();
  await swipe(await page.locator(".stats-cols").evaluate((el) => el.offsetTop - 90));
};

// Fresh mock state with the given sources, on the home page.
async function openHome(page, extraSources = []) {
  await post("/api/__test/reset");
  await post("/api/__test/mock-sources", { sources: [...SOURCES, ...extraSources], health: HEALTH });
  await page.goto(BASE + "/", { waitUntil: "networkidle" });
}

const server = spawn(process.execPath, [fileURLToPath(new URL("./mock-server.mjs", import.meta.url))], {
  env: { ...process.env, PORT: String(PORT) },
  stdio: ["ignore", "pipe", "inherit"],
});
server.stdout.on("data", () => {});

let browser;
try {
  await waitServer();
  await post("/api/__test/reset");
  await post("/api/__test/mock-sources", { sources: SOURCES, health: HEALTH });

  await mkdir(OUT, { recursive: true });
  browser = await chromium.launch();
  // The app's service worker would bypass page.route in scenarios.
  const page = await browser.newPage({ viewport: { width: 1600, height: 900 }, serviceWorkers: "block" });

  const shot = async (name) => {
    await page.waitForTimeout(500); // laisser les animations/WS se stabiliser
    const file = join(OUT, `${name}.png`);
    await page.screenshot({ path: file });
    console.log(`screenshot: ${file}`);
  };
  const openNav = async (label, title) => {
    await page.locator(".nav-item", { hasText: label }).first().click();
    await page.locator(".topbar-title").first().waitFor({ state: "visible" });
    if (title) await page.waitForTimeout(400);
  };

  // 1. Accueil (rangée « Vos sources » + titres récents)
  await page.goto(BASE + "/", { waitUntil: "networkidle" });
  await shot("home");

  // 2. Parcourir — racine « Toutes les sources »
  await openNav("Parcourir");
  await shot("browse");

  // 3. Parcourir — drill-down dans une source cloud
  await page.locator(".content .grid .card", { hasText: "Deezer" }).first().click();
  await page.waitForTimeout(800);
  await shot("browse-source");

  // 4. Sources (cartes + pastilles de santé + OAuth)
  await openNav("Sources");
  await shot("sources");

  // 5. File d'attente
  await openNav("File d'attente");
  await shot("queue");

  // 6. Radios
  await openNav("Radios");
  await shot("radios");

  // 7. Réglages — section Système dépliée (version/build/mise à jour)
  await openNav("Réglages");
  await page.locator(".set-group", { hasText: "Système" }).locator(".set-group-head").first().click();
  await page.waitForTimeout(400);
  await shot("settings");

  // 8. Scénario de l'issue (si enregistré ci-dessus) : `issue-<N>.png`
  if (ISSUE && SCENARIOS[ISSUE]) {
    await SCENARIOS[ISSUE](page);
    await shot(`issue-${ISSUE}`);
  }
} finally {
  if (browser) await browser.close();
  server.kill("SIGTERM");
}
