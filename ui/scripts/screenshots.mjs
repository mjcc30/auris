// Génère les captures d'écran de la documentation (docs/assets/screenshot-*.png).
// Tourne contre le backend mock e2e (e2e/mock-server.mjs) + un proxy local qui
// injecte des sources de démonstration, leurs pastilles de santé et un contenu
// Parcourir — aucun binaire Rust ni matériel audio requis.
//
// Usage (depuis la racine du repo, après `npm run build` dans ui/) :
//   node ui/scripts/screenshots.mjs

import { spawn } from "node:child_process";
import { createServer, request as httpRequest } from "node:http";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";

const UI = fileURLToPath(new URL("..", import.meta.url));
const OUT = fileURLToPath(new URL("../../docs/assets", import.meta.url));
// #395 — sha8 courant du tag `nightly` (release GitHub, body `commit: <sha40>`)
// pour que les captures de mise à jour montrent la vraie version disponible ;
// repli sur le dernier sha connu si l'API est injoignable.
const NIGHTLY_SHA8 = await fetch("https://api.github.com/repos/mjcc30/auris/releases/tags/nightly")
  .then((r) => (r.ok ? r.json() : null))
  .then((j) => (j?.body ?? "").match(/commit: ([0-9a-f]{40})/)?.[1]?.slice(0, 8) ?? null)
  .catch(() => null) ?? "b0230216";
console.log("nightly sha8:", NIGHTLY_SHA8);

const MOCK_PORT = 4180;
const PROXY_PORT = 4181;

// Sources de démonstration : une NAS OK, Deezer lente, YouTube HS (yt-dlp
// absent) pour montrer la pastille rouge, Internet Archive OK.
const SOURCES = [
  { id: "musique", name: "musique", kind: "smb", host: "192.0.2.129", share: "musique", user: "", base_path: "", enabled: true },
  { id: "deezer", name: "Deezer", kind: "deezer", enabled: true },
  { id: "archive", name: "Internet Archive", kind: "archive", enabled: true },
  { id: "youtube", name: "YouTube", kind: "youtube", enabled: true },
];
const HEALTH = [
  { source_id: "musique", ok: true, latency_ms: 87, bytes_read: 262144, detail: "sonde OK", checked_at: 1_700_000_000 },
  { source_id: "deezer", ok: true, latency_ms: 2600, bytes_read: 0, detail: "HTTP 200 (lent)", checked_at: 1_700_000_000 },
  { source_id: "archive", ok: true, latency_ms: 412, bytes_read: 65536, detail: "sonde OK", checked_at: 1_700_000_000 },
  { source_id: "youtube", ok: false, latency_ms: null, bytes_read: 0, detail: "binaire yt-dlp introuvable", checked_at: 1_700_000_000 },
];
const BROWSE_ROOT = [
  { name: "Adele — 25", uri: "src://musique/Adele%20—%2025", is_dir: true, is_audio: false, size: null, format: null },
  { name: "Daft Punk — Discovery", uri: "src://musique/Daft%20Punk%20—%20Discovery", is_dir: true, is_audio: false, size: null, format: null },
  { name: "01 - Skyfall.flac", uri: "src://musique/01%20-%20Skyfall.flac", is_dir: false, is_audio: true, size: 38_400_000, format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 } },
  { name: "02 - One and Only.flac", uri: "src://musique/02%20-%20One%20and%20Only.flac", is_dir: false, is_audio: true, size: 41_200_000, format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 } },
];

const json = (res, body) => {
  res.writeHead(200, { "content-type": "application/json" });
  res.end(JSON.stringify(body));
};

const mock = spawn("node", [`${UI}/e2e/mock-server.mjs`], {
  env: { ...process.env, PORT: String(MOCK_PORT) },
  stdio: "ignore",
});

async function waitMock() {
  for (let i = 0; i < 50; i++) {
    try {
      const r = await fetch(`http://127.0.0.1:${MOCK_PORT}/api/state`);
      if (r.ok) return;
    } catch { /* pas encore prêt */ }
    await new Promise((r) => setTimeout(r, 200));
  }
  throw new Error("mock-server non joignable");
}

// #153 : captures des guides — l'en-tête x-demo modifie certaines réponses GET
// du mock (thème Classipod, réglages lecture actifs, Flow actif, téléchargements).
const ALBUMS_DEMO = [
  { id: "alb1", title: "25", artist: "Adele", year: 2015, cover_track_id: null },
  { id: "alb2", title: "Discovery", artist: "Daft Punk", year: 2001, cover_track_id: null },
  { id: "alb3", title: "Random Access Memories", artist: "Daft Punk", year: 2013, cover_track_id: null },
  { id: "alb4", title: "Kind of Blue", artist: "Miles Davis", year: 1959, cover_track_id: null },
  { id: "alb5", title: "In Rainbows", artist: "Radiohead", year: 2007, cover_track_id: null },
  { id: "alb6", title: "Rumours", artist: "Fleetwood Mac", year: 1977, cover_track_id: null },
  { id: "alb7", title: "The Dark Side of the Moon", artist: "Pink Floyd", year: 1973, cover_track_id: null },
  { id: "alb8", title: "Dummy", artist: "Portishead", year: 1994, cover_track_id: null },
];

const DOWNLOADS_DEMO = {
  jobs: [
    { id: "dl1", uri: "src://archive/rtl/01.mp3", source_id: "archive", title: "Fight Fire With Fire", artist: "Metallica", album: "Ride The Lightning", file_name: "01 - Fight Fire With Fire.mp3", status: "done", total_bytes: 9800000, done_bytes: 9800000, progress: 100, error: null, created_at: 1_700_000_000, finished_at: 1_700_000_042 },
    { id: "dl2", uri: "src://deezer/25/02.mp3", source_id: "deezer", title: "One and Only", artist: "Adele", album: "25", file_name: "02 - One and Only.mp3", status: "active", total_bytes: 4100000, done_bytes: 1722000, progress: 42, error: null, created_at: 1_700_000_100, finished_at: null },
  ],
};

const DEMO_PATHS = new Set(["/api/settings", "/api/library/albums", "/api/flow", "/api/downloads"]);

const fetchMockJson = (path) => new Promise((resolve, reject) => {
  const p = httpRequest({ hostname: "127.0.0.1", port: MOCK_PORT, path, method: "GET" }, (pr) => {
    let b = "";
    pr.on("data", (c) => { b += c; });
    pr.on("end", () => { try { resolve(JSON.parse(b)); } catch (e) { reject(e); } });
  });
  p.on("error", reject);
  p.end();
});

const demoPatch = (demo, pathname, data) => {
  if (demo === "playback" && pathname === "/api/settings") {
    data.playback = { ...data.playback, karaoke: true, karaoke_intensity: 70, automix: true, automix_max_secs: 8, skip_ai: true };
    return data;
  }
  if (demo === "classipod") {
    if (pathname === "/api/settings") { data.appearance = { ...data.appearance, theme: "classipod" }; return data; }
    if (pathname === "/api/library/albums") return ALBUMS_DEMO;
  }
  if (demo === "flow") {
    if (pathname === "/api/flow") return { active: true, started_at: 1_700_000_000, generated_at: 1_700_003_600, count: 24, seed: 42, total_skips: 3 };
    if (pathname === "/api/downloads") return DOWNLOADS_DEMO;
  }
  return undefined;
};

const server = createServer((req, res) => {
  const url = new URL(req.url, "http://proxy");
  if (req.method === "GET" && url.pathname === "/api/sources") return json(res, SOURCES);
  if (req.method === "GET" && url.pathname === "/api/sources/health") return json(res, HEALTH);
  if (req.method === "GET" && url.pathname === "/api/browse") {
    const uri = url.searchParams.get("uri") ?? "";
    if (uri.startsWith("src://musique")) return json(res, BROWSE_ROOT);
    return json(res, []);
  }
  const forward = () => {
    const p = httpRequest(
      { hostname: "127.0.0.1", port: MOCK_PORT, path: req.url, method: req.method, headers: req.headers },
      (pr) => { res.writeHead(pr.statusCode ?? 502, pr.headers); pr.pipe(res); }
    );
    p.on("error", () => { res.writeHead(502); res.end("{}"); });
    req.pipe(p);
  };
  const demo = String(req.headers["x-demo"] ?? "");
  if (req.method === "GET" && demo && DEMO_PATHS.has(url.pathname)) {
    fetchMockJson(url.pathname)
      .then((data) => json(res, demoPatch(demo, url.pathname, data) ?? data))
      .catch(forward);
    return;
  }
  forward();
});
await new Promise((r) => server.listen(PROXY_PORT, "127.0.0.1", r));
await waitMock();

const browser = await chromium.launch();
try {
  const page = await browser.newPage({ viewport: { width: 1600, height: 900 } });
  await page.goto(`http://127.0.0.1:${PROXY_PORT}/`, { waitUntil: "networkidle" });
  await page.waitForTimeout(1000);
  await page.screenshot({ path: `${OUT}/screenshot-home.png` });

  // Panneau « Lecture en cours » (pochette / infos / paroles)
  await page.locator(".player .now .cover").first().click();
  await page.waitForTimeout(600);
  await page.screenshot({ path: `${OUT}/screenshot-player.png` });
  await page.locator(".np-panel .np-close").first().click();
  await page.waitForTimeout(300);

  // Parcourir → source « musique » (grille d'albums + pistes)
  await page.locator(".sidebar .nav-item", { hasText: "Parcourir" }).first().click();
  await page.waitForTimeout(400);
  await page.locator(".sidebar .src-item", { hasText: "musique" }).first().click();
  await page.waitForTimeout(900);
  await page.screenshot({ path: `${OUT}/screenshot-browse.png` });

  // Vue Sources avec les pastilles de santé
  await page.locator(".sidebar .nav-item", { hasText: "Sources" }).first().click();
  await page.waitForTimeout(900);
  await page.screenshot({ path: `${OUT}/screenshot-sources.png` });
  await page.close();

  // #153 — captures des guides (GUIDES.md), pilotées par l'en-tête x-demo :
  // Réglages → Lecture avec karaoké / Automix / skip IA actifs.
  const shot = async (demo, name, navigate) => {
    const p = await browser.newPage({ viewport: { width: 1600, height: 900 } });
    await p.setExtraHTTPHeaders({ "x-demo": demo });
    await p.goto(`http://127.0.0.1:${PROXY_PORT}/`, { waitUntil: "networkidle" });
    await p.waitForTimeout(900);
    await navigate(p);
    await p.screenshot({ path: `${OUT}/screenshot-${name}.png` });
    await p.close();
    console.log("capture", name);
  };

  await shot("playback", "settings-playback", async (p) => {
    await p.locator(".sidebar .nav-item", { hasText: "Réglages" }).first().click();
    await p.waitForTimeout(900);
  });

  // Accueil avec le thème Classipod (Cover Flow visible).
  await shot("classipod", "home-classipod", async () => {});

  // File d'attente avec le badge FLOW actif.
  await shot("flow", "queue-flow", async (p) => {
    await p.locator(".sidebar .nav-item", { hasText: "File d'attente" }).first().click();
    await p.waitForTimeout(900);
  });

  // Téléchargements : un job terminé + un en cours (42 %).
  await shot("flow", "downloads", async (p) => {
    await p.locator(".sidebar .nav-item", { hasText: "Téléchargements" }).first().click();
    await p.waitForTimeout(900);
  });

  // #392 — doc visuelle (quadrants Diátaxis) : modale d'ajout de source,
  // Multiroom, Plugins, Réglages → Système, modale de mise à jour disponible.
  await shot("", "sources-add-modal", async (p) => {
    await p.locator(".sidebar .nav-item", { hasText: "Sources" }).first().click();
    await p.waitForTimeout(700);
    await p.locator("button.btn", { hasText: "Ajouter une source" }).first().click();
    await p.waitForTimeout(600);
  });

  await shot("", "multiroom", async (p) => {
    await p.locator(".sidebar .nav-item", { hasText: "Multiroom" }).first().click();
    await p.waitForTimeout(900);
  });

  await shot("", "plugins", async (p) => {
    await p.locator(".sidebar .nav-item", { hasText: "Plugins" }).first().click();
    await p.waitForTimeout(900);
  });

  await shot("", "settings-system", async (p) => {
    await p.locator(".sidebar .nav-item", { hasText: "Réglages" }).first().click();
    await p.waitForTimeout(700);
    await p.locator(".set-group", { hasText: "Système" }).locator(".set-group-head").first().click();
    await p.waitForTimeout(700);
  });

  // #392 — mise à jour disponible (mock __test/set-update) : modale avec
  // changelog + bouton vert, puis badge vert sur la ligne Système.
  const pUpd = await browser.newPage({ viewport: { width: 1600, height: 900 } });
  await pUpd.request.post(`http://127.0.0.1:${PROXY_PORT}/api/__test/set-update`, {
    data: {
      update: {
        current_version: "0.9.0",
        latest_version: `nightly-${NIGHTLY_SHA8}`,
        update_available: true,
        release_url: "https://github.com/mjcc30/auris/releases/tag/nightly",
        checked_at: 1767000000,
        channel: "nightly",
        error: null,
        notes: "- badge vert « v… disponible » sur la ligne Système\n- changelog de la release dans la modale\n- barre de progression + « N\u2019éteignez pas l\u2019appareil »\n- overlay « Connexion perdue » avec reconnexion auto"
      },
    },
  });
  await pUpd.goto(`http://127.0.0.1:${PROXY_PORT}/`, { waitUntil: "networkidle" });
  await pUpd.waitForTimeout(800);
  await pUpd.locator(".sidebar .nav-item", { hasText: "Réglages" }).first().click();
  await pUpd.waitForTimeout(700);
  await pUpd.locator(".set-group", { hasText: "Système" }).locator(".set-group-head").first().click();
  await pUpd.waitForTimeout(600);
  await pUpd.locator(".set-row", { hasText: "Mise à jour" }).getByRole("button", { name: "Vérifier les mises à jour" }).click();
  await pUpd.waitForTimeout(1000);
  await pUpd.screenshot({ path: `${OUT}/screenshot-update-modal.png` });
  console.log("capture update-modal");
  const closeBtn = pUpd.locator(".modal-bg .modal").locator(".btn.ghost", { hasText: "Fermer" });
  if (await closeBtn.count()) await closeBtn.click();
  await pUpd.waitForTimeout(400);
  await pUpd.screenshot({ path: `${OUT}/screenshot-update-badge.png` });
  console.log("capture update-badge");
  await pUpd.close();

  // #392 — mini-vidéo du premier lancement : Parcourir → source → « Tout lire ».
  const vctx = await browser.newContext({
    viewport: { width: 1280, height: 720 },
    recordVideo: { dir: `${OUT}/video-tmp`, size: { width: 1280, height: 720 } },
  });
  const pv = await vctx.newPage();
  await pv.goto(`http://127.0.0.1:${PROXY_PORT}/`, { waitUntil: "networkidle" });
  await pv.waitForTimeout(1500);
  await pv.locator(".sidebar .nav-item", { hasText: "Parcourir" }).first().click();
  await pv.waitForTimeout(700);
  await pv.locator(".sidebar .src-item", { hasText: "musique" }).first().click();
  await pv.waitForTimeout(1000);
  await pv.locator("button.btn.ghost.sm", { hasText: "Tout lire" }).first().click();
  await pv.waitForTimeout(5000);
  await pv.locator(".playerbar .pp, .player .pp, button[title*='Lecture'], button[title*='Pause']").first().click().catch(() => {});
  await pv.waitForTimeout(1500);
  await vctx.close();
  const fs = await import("node:fs");
  const tmpVid = fs.readdirSync(`${OUT}/video-tmp`).find((f) => f.endsWith(".webm"));
  if (tmpVid) fs.renameSync(`${OUT}/video-tmp/${tmpVid}`, `${OUT}/video-first-play.webm`);
  fs.rmSync(`${OUT}/video-tmp`, { recursive: true, force: true });
  console.log("vidéo ->", `${OUT}/video-first-play.webm`);

  console.log("captures OK ->", OUT);
} finally {
  await browser.close();
  server.close();
  mock.kill();
}
