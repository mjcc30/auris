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
const MOCK_PORT = 4180;
const PROXY_PORT = 4181;

// Sources de démonstration : une NAS OK, Deezer lente, YouTube HS (yt-dlp
// absent) pour montrer la pastille rouge, Internet Archive OK.
const SOURCES = [
  { id: "musique", name: "musique", kind: "smb", host: "192.168.50.129", share: "musique", user: "", base_path: "", enabled: true },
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

const server = createServer((req, res) => {
  const url = new URL(req.url, "http://proxy");
  if (req.method === "GET" && url.pathname === "/api/sources") return json(res, SOURCES);
  if (req.method === "GET" && url.pathname === "/api/sources/health") return json(res, HEALTH);
  if (req.method === "GET" && url.pathname === "/api/browse") {
    const uri = url.searchParams.get("uri") ?? "";
    if (uri.startsWith("src://musique")) return json(res, BROWSE_ROOT);
    return json(res, []);
  }
  const p = httpRequest(
    { hostname: "127.0.0.1", port: MOCK_PORT, path: req.url, method: req.method, headers: req.headers },
    (pr) => { res.writeHead(pr.statusCode ?? 502, pr.headers); pr.pipe(res); }
  );
  p.on("error", () => { res.writeHead(502); res.end("{}"); });
  req.pipe(p);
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

  console.log("captures OK ->", OUT);
} finally {
  await browser.close();
  server.close();
  mock.kill();
}
