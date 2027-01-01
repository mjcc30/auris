import { join } from "node:path";

import { devices } from "@playwright/test";

import { musicAppsScenario } from "./screenshots-music-apps.mjs";

// Scénarios par issue pour ui/e2e/screenshots.mjs (#322) : rejoués tels quels sur main
// (avant) et sur la branche de la PR (après). Une entrée par issue visuelle.
// `BASE`, `OUT`, `post` et `openHome` viennent de screenshots.mjs.

// Scénarios spécifiques à une issue : rejoués tels quels sur main (avant) et
// sur la branche de la PR (après) — la différence entre les deux captures
// montre que l'issue est résolue. Ajouter un entry par nouvelle issue visuelle.
export const buildScenarios = ({ BASE, OUT, post, openHome }) => ({
  // #1136: a reload with a chosen theme, as it looks before the settings answer.
  1136: async (page) => {
    await page.request.put(`${BASE}/api/settings`, { data: { appearance: { theme: "aurora", accent: "#D4AF37" } } });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.route("**/api/settings", () => {}); // held back for the shot
    await page.reload({ waitUntil: "domcontentloaded" });
    await page.locator(".app .content").waitFor();
  },
  // #1087: one "Music apps" section instead of "Share" and "Network".
  1087: musicAppsScenario({ BASE, OUT, post }),
  // #314 (PR #325) — éditer une source SMB re-sonde : la pastille HS doit repasser verte.
  314: async (page) => {
    await post("/api/__test/reset");
    // raw fetch helper: the body IS the payload (no playwright-style `data:` wrapper)
    await post("/api/__test/mock-sources", {
      sources: [{ id: "nas", name: "musique", enabled: true, kind: "smb", host: "192.0.2.254", share: "musique", user: "", password: "", base_path: "" }],
      health: { nas: { source_id: "nas", ok: false, latency_ms: null, bytes_read: null, detail: "hôte injoignable 192.0.2.254:445", checked_at: 0 } },
    });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    const card = page.locator(".src-card", { hasText: "musique" }).first();
    await card.waitFor({ state: "visible", timeout: 10000 });
    // ouvrir la modale d'édition de la carte SMB et corriger l'adresse
    await card.locator('button[title="Modifier"]').click();
    await page.locator(".modal").first().locator("label", { hasText: "Adresse IP du NAS" }).locator("input").fill("192.0.2.129");
    await page.getByRole("button", { name: "Enregistrer les modifications" }).click();
    await page.waitForTimeout(1500); // laisser la re-sonde (ou l'absence de re-sonde) se refléter
    await page.locator(".modal-bg").last().waitFor({ state: "detached", timeout: 5000 }).catch(() => {});
    await page.waitForTimeout(500);
  },
  // #316 (PR #327) — la modale YouTube propose un sélecteur de qualité (itag).
  316: async (page) => {
    await post("/api/__test/reset");
    await post("/api/ytdlp/install", {});
    await post("/api/__test/mock-sources", { sources: [], health: {} });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await page.getByRole("button", { name: "Ajouter une source" }).click();
    await page.locator(".seg-btn", { hasText: "YouTube (yt-dlp)" }).click();
    await page.waitForTimeout(400);
  },
  // #875 — yt-dlp absent: the Add-source modal offers no YouTube tab.
  875: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/mock-sources", { sources: [], health: {} });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await page.getByRole("button", { name: "Ajouter une source" }).click();
    await page.waitForTimeout(400);
  },
  // #739 — editing a SMB source: the password field shows the masked secret
  // instead of starting empty (saving used to erase the stored password).
  739: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/mock-sources", {
      sources: [{ id: "nas", name: "musique", enabled: true, kind: "smb", host: "192.0.2.129", share: "musique", user: "auris", password: "********", base_path: "" }],
      health: { nas: { source_id: "nas", ok: true, latency_ms: 4, bytes_read: 0, detail: "", checked_at: 0 } },
    });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    const card = page.locator(".src-card", { hasText: "musique" }).first();
    await card.waitFor({ state: "visible", timeout: 10000 });
    await card.locator('button[title="Modifier"]').click();
    await page.locator(".modal").first().waitFor({ state: "visible" });
    await page.waitForTimeout(400);
  },
  // #767 — multi-source search: results grouped by source with distinct icons and hover labels.
  767: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/mock-sources", {
      sources: [
        { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
        { id: "mock-nas", name: "NAS musique", enabled: true, kind: "smb" },
        { id: "mock-archive", name: "Internet Archive", enabled: true, kind: "archive" },
        { id: "mock-deezer", name: "Deezer · extraits 30 s", enabled: true, kind: "deezer" },
        { id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" },
      ],
      health: {},
    });
    await page.route("**/api/library/search*", (route) => route.fulfill({
      json: {
        tracks: {
          total: 2,
          items: [
            { id: "jm1", title: "All I Want", artist: "Joni Mitchell", album: "Blue", album_artist: "Joni Mitchell", duration_secs: 214, track_number: 1, disc_number: 1, year: 1971, genre: "Folk", uri: "src://mock-local/blue/01.flac", source_id: "mock-local", format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, size_bytes: null, has_cover: false },
            { id: "jm2", title: "River", artist: "Joni Mitchell", album: "Blue", album_artist: "Joni Mitchell", duration_secs: 240, track_number: 8, disc_number: 1, year: 1971, genre: "Folk", uri: "src://mock-nas/blue/08.flac", source_id: "mock-nas", format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 }, size_bytes: null, has_cover: false },
          ],
        },
        albums: { total: 0, items: [] },
        artists: { total: 0, items: [] },
        playlists: { total: 0, items: [] },
        radios: { total: 0, items: [] },
        sources: {
          total: 3,
          items: [
            { name: "Joni Mitchell - Blue (1971) [FLAC]", uri: "src://mock-archive/item/joni-mitchell-blue-1971", is_dir: true, size: null, format: null, is_audio: false },
            { name: "All I Want — Joni Mitchell (Blue)", uri: "src://mock-deezer/track/101", is_dir: false, size: null, format: null, is_audio: true },
            { name: "Blue (2021 Remaster) — Joni Mitchell", uri: "src://mock-qobuz/album/jm-blue-2021", is_dir: true, size: null, format: null, is_audio: false },
          ],
        },
      },
    }));
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Recherche" }).first().click();
    const hero = page.locator(".search-hero input");
    await hero.fill("joni mitchell blue");
    await hero.press("Enter");
    await page.locator(".content h2", { hasText: "Sources externes" }).first().waitFor({ state: "visible", timeout: 10000 });
    await page.waitForTimeout(400);
  },
  // #772 — search external sources folder rows without redundant browse hint.
  772: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/mock-sources", {
      sources: [
        { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
        { id: "mock-archive", name: "archive.org", enabled: true, kind: "archive" },
        { id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" },
      ],
      health: {},
    });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Recherche" }).first().click();
    const hero = page.locator(".search-hero input");
    await hero.fill("metallica");
    await hero.press("Enter");
    await page.locator(".cat-chips .chip-btn", { hasText: "Sources externes" }).first().click();
    await page.locator(".content h2", { hasText: "Sources externes" }).first().waitFor({ state: "visible", timeout: 10000 });
    await page.waitForTimeout(400);
  },
  // #477 (PR #488) — page Recherche v2 : barre compacte + chips de catégories
  // avec compteurs + filtres/tri. Sur main (avant) : h1 + grand hero. Le wait
  // sur `.content h2` fonctionne avec l'ancien et le nouveau mock.
  477: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/mock-sources", {
      sources: [
        { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
        { id: "mock-archive", name: "archive.org", enabled: true, kind: "http" },
        { id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" },
      ],
      health: {},
    });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Recherche" }).first().click();
    const hero = page.locator(".search-hero input");
    await hero.fill("metallica");
    await hero.press("Enter");
    await page.locator(".content h2").first().waitFor({ state: "visible", timeout: 10000 });
    await page.waitForTimeout(600);
  },
  // #578 (PR #583) — ligne « Cache des flux Archive.org » de Réglages > Lecture
  // (usage, interrupteur, vidage). Sur main (avant) la ligne n'existe pas : la
  // capture est centrée sur « Lecture gapless », la ligne juste au-dessus.
  578: async (page) => {
    await post("/api/__test/reset");
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Réglages" }).first().click();
    await page.locator(".topbar-title").first().waitFor({ state: "visible" });
    const playback = page.locator(".set-group", { hasText: "Lecture" }).first();
    if (!(await playback.evaluate((el) => el.classList.contains("open")))) {
      await playback.locator(".set-group-head").first().click();
    }
    const row = page.locator(".set-row", { hasText: "Cache des flux Archive.org" });
    const target = (await row.count())
      ? row.first()
      : page.locator(".set-row", { hasText: "Lecture gapless" }).first();
    await target.evaluate((el) => el.scrollIntoView({ block: "center" }));
    await page.waitForTimeout(600);
  },
  // #34 (PR !527) — carte Bluetooth dans Réglages : un périphérique appairé,
  // de confiance et connecté (Eris Sub 8BT) + la sortie A2DP correspondante.
  // Sur main (avant) la section Bluetooth n'existe pas : la capture montre
  // Réglages sans la carte.
  34: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/mock-bluetooth", {
      available: true,
      version: "5.66",
      management: "bluetoothctl",
      os: "linux",
      adapter_on: true,
      adapter_state: "on",
      scanning: false,
      devices: [
        { mac: "58:4C:9A:01:02:03", name: "Eris Sub 8BT", paired: true, trusted: true, connected: true, audio: true, output_name: "bluez_output.58_4C_9A_01_02_03.a2dp_sink" },
      ],
      found: [],
      bt_outputs: [{ name: "bluez_output.58_4C_9A_01_02_03.a2dp_sink", mac: "58:4C:9A:01:02:03", is_default: false }],
      log: [],
      error: null,
    });
    await fetch(`${BASE}/api/settings`, {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ bluetooth: { enabled: true, auto_connect: true, preferred: "58:4C:9A:01:02:03" } }),
    });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    // NB: openNav est scopé au bloc try du bas de fichier — navigation inline ici
    await page.locator(".nav-item", { hasText: "Réglages" }).first().click();
    await page.locator(".topbar-title").first().waitFor({ state: "visible" });
    await page.locator(".set-group", { hasText: "Bluetooth" }).locator(".set-group-head").first().click();
    await page.waitForTimeout(800);
  },
  // #669 — the counters line under the build is truncated (large library), no tooltip.
  669: async (page) => {
    await openHome(page);
    await page.route("**/api/library/stats", (route) => route.fulfill({
      json: { tracks: 163881, albums: 11690, artists: 7224, playtime_secs: 41_000_000 },
    }));
    await page.reload({ waitUntil: "networkidle" });
    await page.locator(".sysinfo .stats", { hasText: "163" }).hover();
  },
  // #667 — nothing loaded (empty queue, no current track): the player bar stays.
  667: async (page) => {
    await openHome(page);
    await post("/api/queue/clear");
    await post("/api/player/stop");
    // The mock's stop keeps position, duration and format: serve a clean state and mute the WS.
    const state = await (await fetch(`${BASE}/api/state`)).json();
    await page.route("**/api/state", (route) => route.fulfill({
      json: { ...state, position_secs: 0, duration_secs: 0, current_format: null },
    }));
    await page.routeWebSocket(/./, () => {});
    await page.reload({ waitUntil: "networkidle" });
    await page.locator("footer.player", { hasText: "Aucune lecture" }).waitFor();
  },
  // #671 — item opened from a search result: Browse has no Back button to the results.
  671: async (page) => {
    await openHome(page, [{ id: "mock-archive", name: "archive.org", enabled: true, kind: "archive" }]);
    await page.locator(".nav-item", { hasText: "Recherche" }).first().click();
    const input = page.locator(".search-hero input");
    await input.fill("metallica");
    await input.press("Enter");
    await page.locator("tr.link", { hasText: "Ride The Lightning (Album)" }).click();
    await page.getByText("01 - Fight Fire With Fire.flac").waitFor();
  },
  // #755 — archive.org search: collection / year / creator / format / sort filters.
  755: async (page) => {
    await openHome(page, [{ id: "mock-archive", name: "archive.org", enabled: true, kind: "archive" }]);
    await page.locator(".nav-item", { hasText: "Recherche" }).first().click();
    const input = page.locator(".search-hero input");
    await input.fill("blue");
    await input.press("Enter");
    await page.locator(".chips .chip-btn", { hasText: "archive.org" }).click();
    await page.locator("tr.link").first().waitFor({ timeout: 3000 }).catch(() => {}); // main has no archive filters: nothing to wait for
    // after: the filters modal (absent on main)
    const filters = page.getByRole("button", { name: /Filtres archive.org/ });
    if (await filters.count()) { await filters.click(); await page.locator(".modal").waitFor(); }
  },
  // #665 — archive.org item header: open on archive.org + download the album into Auris.
  665: async (page) => {
    await openHome(page, [{ id: "mock-arch2", name: "archive.org", enabled: true, kind: "archive" }]);
    await page.locator(".nav-item", { hasText: "Parcourir" }).first().click();
    await page.locator(".content .card", { hasText: "archive.org" }).first().click();
    await page.locator(".content .card", { hasText: "KindOfBlue" }).click();
    await page.locator(".content .card", { hasText: "So What.flac" }).waitFor();
  },
  // #668 — "play on" menu with the other devices where Auris is open.
  668: async (page) => {
    await openHome(page);
    await page.locator('footer.player button[aria-label^="Plus d\'options"]').click();
    await page.locator(".more-item", { hasText: "Lire sur" }).click();
    await page.locator(".output-menu").waitFor();
    // after #668: the tile unfolds the other open devices (before: a "planned" toast)
    await page.locator(".out-tile", { hasText: "Autres dispositifs" }).click();
    await page.waitForTimeout(400);
  },
  // #714 — Qobuz track playing: Infos tab of the now-playing panel (source
  // name + external link, source cover in the player bar). Main has neither.
  714: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/mock-sources", { sources: [{ id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" }], health: {} });
    await post("/api/player/play", { queue: [{
      id: "q77", title: "Aerials", artist: "System of a Down", album: "Toxicity", album_artist: "System of a Down",
      duration_secs: 235, track_number: 14, disc_number: null, year: null, genre: null,
      uri: "src://mock-qobuz/track/77", source_id: "mock-qobuz", format: { kind: "pcm", sample_rate: 96000, bits: 24, channels: 2 },
      size_bytes: null, has_cover: false, external_url: "https://open.qobuz.com/track/77",
    }], index: 0 });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator("footer.player .cover[role='button']").click();
    await page.locator(".np-tab", { hasText: "Infos" }).click();
    await page.locator(".np-infos").getByText("Cette piste").waitFor();
    await page.waitForTimeout(400);
  },
  // #727 — FLAC 24/96 playing: the codec shows in the player bar badge and the Infos tab.
  727: async (page) => {
    await post("/api/__test/reset");
    const fmt = { kind: "pcm", codec: "flac", sample_rate: 96000, bits: 24, channels: 2 };
    await post("/api/player/play", { queue: [{
      id: "f96", title: "So What", artist: "Miles Davis", album: "Kind of Blue", album_artist: "Miles Davis",
      duration_secs: 545, track_number: 1, disc_number: null, year: 1959, genre: null,
      uri: "local://music/kob/01.flac", source_id: "mock-local", format: fmt,
      size_bytes: null, has_cover: false,
    }], index: 0 });
    const state = await (await fetch(`${BASE}/api/state`)).json();
    await page.route("**/api/state", (route) => route.fulfill({ json: { ...state, current_format: fmt } }));
    await page.routeWebSocket(/./, () => {});
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator("footer.player").getByText("FLAC · 24 bits / 96 kHz").first().waitFor();
    await page.locator("footer.player .cover[role='button']").click();
    await page.locator(".np-tab", { hasText: "Infos" }).click();
    await page.waitForTimeout(400);
  },
  // #754 — DSD128 track playing (DSD rate in Hz, as the backend reports it): format badge of the player bar.
  754: async (page) => {
    await post("/api/__test/reset");
    await post("/api/player/play", { queue: [{
      id: "d128", title: "All I Want", artist: "Joni Mitchell", album: "Blue", album_artist: "Joni Mitchell",
      duration_secs: 216, track_number: 1, disc_number: null, year: 1971, genre: null,
      uri: "local://music/blue/01.dsf", source_id: "mock-local", format: { kind: "dsd", sample_rate: 5644800, channels: 2 },
      size_bytes: null, has_cover: false,
    }], index: 0 });
    const state = await (await fetch(`${BASE}/api/state`)).json();
    await page.route("**/api/state", (route) => route.fulfill({
      json: { ...state, current_format: { kind: "dsd", sample_rate: 5644800, channels: 2 } },
    }));
    await page.routeWebSocket(/./, () => {});
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator("footer.player").getByText(/DSD\d* · 2 ch/i).first().waitFor();
  },
  // #590 — Settings Last.fm section with stored credentials: before = api_key in clear text, after = masked SecretInput + Remove button.
  590: async (page) => {
    await post("/api/__test/reset");
    const cur = await (await fetch(`${BASE}/api/settings`)).json();
    await fetch(`${BASE}/api/settings`, {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        ...cur,
        lastfm: { ...cur.lastfm, api_key: "a".repeat(32), shared_secret: "lf-shot-secret", session_key: "lf-shot-sk" },
        listenbrainz: { ...cur.listenbrainz, user_token: "lb-shot-token" },
      }),
    });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Réglages" }).first().click();
    const lf = page.locator(".set-group", { hasText: "Last.fm / MusicBrainz" });
    await lf.waitFor();
    await lf.locator(".set-group-head").click();
    await lf.locator(".set-row", { hasText: "Clés API Last.fm" }).waitFor();
    await lf.scrollIntoViewIfNeeded();
  },
  // #562 — Player bar with active shuffle, repeat-one icon, and seeked progression.
  562: async (page) => {
    await openHome(page);
    await page.locator("footer.player button.ctl-shuffle").click();
    const rep = page.locator("footer.player button.ctl-repeat");
    await rep.click();
    await rep.click();
    await page.locator('footer.player input[type="range"][aria-label="Progression"]').fill("90");
  },
  // #771 — Power options modal: distinguishes "Redémarrer Auris" vs host
  // "Redémarrer l'appareil" / "Éteindre l'appareil" and shows backend error inline.
  771: async (page) => {
    await openHome(page);
    await page.route("**/api/system/reboot", (route) => route.fulfill({
      status: 403,
      contentType: "application/json",
      body: JSON.stringify({
        error: "Call to Reboot failed: Access denied — configurer /etc/sudoers.d/auris-power",
      }),
    }));
    await page.locator(".sidebar .sys-icons button[aria-label='Alimentation']").click();
    const modal = page.locator(".modal-bg .modal", { hasText: "Options d'alimentation" });
    await modal.waitFor({ state: "visible" });
    await modal.locator(".modal-foot .btn", { hasText: /Redémarrer l'appareil|^Redémarrer$/ }).click();
    await page.waitForTimeout(300);
  },
  // #781 — mobile player "⋯" menu clipped in portrait (overflow:hidden on .player)
  // and cut off at the top in landscape (no max-height/overflow-y).
  781: async (page) => {
    await page.setViewportSize({ width: 412, height: 892 });
    await openHome(page);
    await page.locator('footer.player button[aria-label^="Plus d\'options"]').click();
    await page.waitForTimeout(300);
  },
  // #786 — phone, page scrolled to the bottom: before, the whole document
  // scrolls and an empty band shows under the tab bar; after, nothing moves.
  786: async (page) => {
    await page.setViewportSize({ width: 412, height: 839 });
    await post("/api/__test/reset");
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
    await page.waitForTimeout(300);
  },
  // #794 — Signal path of a native DSD stream (ALSA direct, no DoP).
  794: async (page) => {
    await post("/api/__test/reset");
    await fetch(`${BASE}/api/settings`, { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ playback: { ...(await (await fetch(`${BASE}/api/settings`)).json()).playback, dsd_mode: "native" } }) });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".icon-btn-out[aria-label^='Plus d']").first().click();
    await page.locator(".more-item", { hasText: "Signal path" }).click();
    await page.locator(".modal.wide").waitFor({ state: "visible", timeout: 10000 });
    await page.waitForTimeout(300);
  },
  // #787 — full-screen display mode on an iPad in portrait (768x950, Safari bars): before,
  // the exit button and Volume + are cut off on the right; after, ✕ and ⋮ sit in the corner.
  787: async (page) => {
    await page.setViewportSize({ width: 768, height: 950 });
    await openHome(page);
    await page.locator('footer.player button[aria-label^="Plus d\'options"]').click();
    await page.locator(".more-item", { hasText: "Affichage plein écran" }).click();
    await page.locator(".display").waitFor();
    await page.waitForTimeout(400);
  },
  // #582 — a Spotify link typed in Search: before, a plain keyword search with no
  // result; after, "Spotify · <type> <name>" and its tracks in the track table.
  582: async (page) => {
    await post("/api/__test/reset");
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const input = page.locator(".search-hero input");
    await input.fill("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M");
    await input.press("Enter");
    await page.waitForTimeout(600);
  },
  // #852 — a Spotify album link in Search: before, a "Spotify · album <name>" title
  // over the track table; after, the album view header (cover, artist · year · tracks).
  852: async (page) => {
    await post("/api/__test/reset");
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const input = page.locator(".search-hero input");
    await input.fill("https://open.spotify.com/album/4m2880jivSbbyEGAKfITCa");
    await input.press("Enter");
    await page.waitForTimeout(600);
  },
  // #788 — Flow started from Home: before, a gold button with an "ON" pill
  // (a FLOW pill in the Queue); after, the same ghost toggle as "Mix auto", pressed.
  788: async (page) => {
    await openHome(page);
    await page.locator(".toolbar button", { hasText: "Flow" }).first().click();
    await page.waitForTimeout(600);
  },
  // #737 — Spotify Connect as a source: the Sources view shows a Spotify card
  // with the librespot status pill and Start/Stop buttons, and the add-source
  // modal offers a « Spotify Connect » tab.
  737: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/mock-sources", {
      sources: [{
        id: "spotify", name: "Spotify Connect", enabled: true, kind: "spotify",
        device_name: "Salon", username: "user@example.com", password: "********",
        credentials_path: "", bitrate: 320, backend: "", alsa_device: "default", cache_dir: "",
      }],
      health: {},
    });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    const card = page.locator(".src-card", { hasText: "Spotify Connect" }).first();
    await card.waitFor({ state: "visible", timeout: 10000 });
    await page.waitForTimeout(500);
  },
  // #832 — sur un titre Spotify de la file, le menu « Choisir une autre vidéo »
  // liste les copies candidates (source, titre, durée, écart de durée).
  // Avant (main) : le bouton n'existe pas — les étapes sont tolérantes, la
  // capture « avant » montre la file sans menu, la capture « après » le menu ouvert.
  832: async (page) => {
    await post("/api/__test/reset");
    await post("/api/queue/add", { uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT", title: "Never Gonna Give You Up (Spotify)" });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "File d'attente" }).click();
    await page.locator("table.tracks tbody tr").first().waitFor({ state: "visible", timeout: 10000 });
    await page.locator('button[aria-label="Choisir une autre vidéo"]').click({ timeout: 5000 }).catch(() => {});
    await page.locator(".ctx-menu .ctx-item", { hasText: "YouTube" }).first().waitFor({ state: "visible", timeout: 5000 }).catch(() => {});
    await page.waitForTimeout(500);
  },
  // #833 — piste Spotify hors bibliothèque : le panneau Infos affiche la source
  // de la copie jouée (« Spotify → Internet Archive (copie trouvée) ») et la
  // barre de lecture porte le badge de la copie, au lieu d'une source invisible.
  // Avant #833 : ni badge ni ligne de copie résolue — les attentes sont
  // tolérantes, la capture « avant » montre l'ancien état.
  833: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/mock-sources", {
      sources: [
        { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
        { id: "mock-archive", name: "Internet Archive", enabled: true, kind: "archive" },
        { id: "mock-deezer", name: "Deezer · extraits 30 s", enabled: true, kind: "deezer" },
      ],
      health: {},
    });
    // jouer une piste Spotify (hors bibliothèque) résolue vers une copie archive.org
    await post("/api/player/play", {
      queue: [{
        id: "sp833", title: "Never Gonna Give You Up", artist: "Rick Astley", album: "",
        album_artist: "Rick Astley", duration_secs: 213, track_number: null, disc_number: null,
        year: 1987, genre: null, uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT", source_id: "spotify",
        format: null, size_bytes: null, has_cover: false,
        external_url: "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
      }],
      index: 0,
    });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    // badge de la copie résolue dans la barre de lecture (absent avant #833)
    await page.locator("footer.player .src-badge").first().waitFor({ state: "visible", timeout: 5000 }).catch(() => {});
    // panneau Infos : bloc « Source » avec la copie résolue
    await page.locator("footer.player .cover").click();
    await page.locator(".np-tab", { hasText: "Infos" }).click();
    await page.locator(".np-panel .np-h", { hasText: "Source" }).first().waitFor({ state: "visible", timeout: 5000 }).catch(() => {});
    await page.waitForTimeout(500);
  },
  // #850 — Réglages → Accès distant (Tailscale, lecture seule). Sur main (avant)
  // la section n'existe pas : la capture montre la vue Réglages actuelle. Sur la
  // branche (après) : issue-850.png = « Pas encore publié », plus une capture par
  // état (issue-850-<état>.png).
  850: async (page) => {
    await post("/api/__test/reset");
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Réglages" }).click();
    await page.locator(".set-group", { hasText: "Système" }).first().waitFor();
    const group = page.locator(".set-group", { hasText: "Accès distant" });
    if ((await group.count()) === 0) return; // before: nothing to open yet
    const open = async (state) => {
      await post("/api/__test/remote-access", { state });
      await page.reload({ waitUntil: "networkidle" });
      await page.locator(".nav-item", { hasText: "Réglages" }).click();
      await group.locator(".set-group-head").click();
      await group.locator(".remote-access .pill").first().waitFor();
      await group.scrollIntoViewIfNeeded();
      await page.waitForTimeout(400);
    };
    for (const state of ["not_installed", "stopped", "ready"]) {
      await open(state);
      await page.screenshot({ path: join(OUT, `issue-850-${state}.png`) });
    }
    await open("not_published");
  },
  // #874 — Réglages → Accès distant : installation de Tailscale depuis l'UI.
  // Sur main (avant) : pas de bloc « binaire géré », pas de bouton
  // d'installation. Sur la branche (après) : issue-874-installed.png = binaire
  // installé depuis le panneau (consentement accepté), issue-874-login.png =
  // URL de login headless après « Connecter au tailnet » ; la capture finale
  // issue-874.png montre ce dernier état.
  874: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/remote-access", { state: "not_installed" });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Réglages" }).click();
    const group = page.locator(".set-group", { hasText: "Accès distant" });
    if ((await group.count()) === 0) return; // before: section absent
    await group.locator(".set-group-head").click();
    // the managed block mounts once the status request answered
    await group.locator(".ra-managed").waitFor({ timeout: 5000 }).catch(() => {});
    const install = group.getByRole("button", { name: "Installer Tailscale", exact: true });
    if ((await install.count()) === 0) return; // before: no managed install yet
    // after: install from the panel (consent popup accepted)
    page.once("dialog", (d) => d.accept());
    await install.click();
    await group.locator(".ra-managed", { hasText: "Installé" }).waitFor({ timeout: 5000 }).catch(() => {});
    await group.scrollIntoViewIfNeeded();
    await page.waitForTimeout(400);
    await page.screenshot({ path: join(OUT, "issue-874-installed.png") });
    // headless flow: « Connecter au tailnet » shows the login URL
    await page.reload({ waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Réglages" }).click();
    const g2 = page.locator(".set-group", { hasText: "Accès distant" });
    await g2.locator(".set-group-head").click();
    await g2.locator(".ra-managed").waitFor({ timeout: 5000 }).catch(() => {});
    await g2.getByRole("button", { name: "Connecter au tailnet" }).click();
    await g2.locator(".ra-login a").waitFor({ timeout: 5000 }).catch(() => {});
    await g2.scrollIntoViewIfNeeded();
    await page.waitForTimeout(400);
    await page.screenshot({ path: join(OUT, "issue-874-login.png") });
  },
  // #880 — Réglages → Accès distant : un seul bouton « Configurer Tailscale »
  // (up puis serve). Avant (base) : deux boutons « Connecter au tailnet » /
  // « Publier en HTTPS » → issue-880-before.png. Après : bouton unique,
  // issue-880-after.png (binaire installé), issue-880-login.png (URL de login
  // headless affichée après le clic), issue-880-ready.png (machine déjà
  // authentifiée : up puis serve enchaînés, état Prêt).
  880: async (page) => {
    const open = async (state) => {
      await post("/api/__test/reset");
      await post("/api/__test/remote-access", { state });
      await page.goto(BASE + "/", { waitUntil: "networkidle" });
      await page.locator(".nav-item", { hasText: "Réglages" }).click();
      const group = page.locator(".set-group", { hasText: "Accès distant" });
      await group.locator(".set-group-head").click();
      await group.locator(".ra-managed").waitFor({ timeout: 5000 }).catch(() => {});
      return group;
    };
    const shot = async (group, name) => {
      await group.scrollIntoViewIfNeeded();
      await page.waitForTimeout(400);
      await page.screenshot({ path: join(OUT, name) });
    };
    // managed binary installed through the panel, machine not yet on the tailnet
    let group = await open("not_installed");
    const install = group.getByRole("button", { name: "Installer Tailscale", exact: true });
    if ((await install.count()) === 0) return;
    page.once("dialog", (d) => d.accept());
    await install.click();
    await group.locator(".ra-managed", { hasText: "Installé" }).waitFor({ timeout: 5000 }).catch(() => {});
    const legacy = group.getByRole("button", { name: "Connecter au tailnet" });
    if ((await legacy.count()) > 0) { await shot(group, "issue-880-before.png"); return; }
    await shot(group, "issue-880-after.png");
    await group.getByRole("button", { name: "Configurer Tailscale" }).click();
    await group.locator(".ra-login a").waitFor({ timeout: 5000 }).catch(() => {});
    await shot(group, "issue-880-login.png");
    group = await open("not_published");
    await group.getByRole("button", { name: "Configurer Tailscale" }).click();
    await group.getByRole("status", { hasText: "Prêt" }).waitFor({ timeout: 5000 }).catch(() => {});
    await shot(group, "issue-880-ready.png");
  },
  // #872 — Spotify probe source (30 s previews via embed pages, no account).
  // On main (before) the « Spotify (30 s) » tab does not exist in the add-source
  // modal. On the branch (after): the tab is present, and the real flow — paste
  // a link in Search, « Écouter les extraits 30 s » opens the probe browse tree
  // with its playable tracks and remote covers.
  872: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/mock-sources", { sources: [{ id: "mock-sp", name: "Spotify (30 s)", kind: "spotifyprobe", enabled: true }], health: {} });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await page.getByRole("button", { name: "Ajouter une source" }).click();
    const tab = page.locator(".seg-btn", { hasText: "Spotify (30 s)" });
    if ((await tab.count()) === 0) return; // before: tab does not exist yet
    await tab.click();
    await page.waitForTimeout(400);
    await page.locator(".modal-head .icon-btn").click();
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const hero = page.locator(".search-hero input");
    await hero.fill("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M");
    await hero.press("Enter");
    await page.getByRole("button", { name: "Écouter les extraits 30 s" }).click();
    await page.waitForTimeout(800);
  },
  // #870 — fixes UI du matching Spotify (retour de test mjcc30) : icône video
  // redimensionnée, pochette Spotify propagée jusqu'à l'affichage, lien de la
  // copie jouée et icône de marque dans le panneau Infos, bouton d'ouverture
  // de chaque copie dans le menu « Choisir une autre vidéo ».
  // Avant (main) : cover_url ignorée, pas de lien de copie ni de bouton
  // d'ouverture — les attentes sont tolérantes, la capture « avant » montre
  // l'ancien état. Captures : issue-870-infos.png (panneau Infos) puis
  // issue-870.png (menu de matching ouvert, état final du runner).
  870: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/mock-sources", {
      sources: [
        { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
        { id: "yt", name: "YouTube", enabled: true, kind: "youtube" },
        { id: "mock-archive", name: "Internet Archive", enabled: true, kind: "archive" },
      ],
      health: {},
    });
    // piste Spotify hors bibliothèque avec sa pochette distante (#870) ;
    // le mock la résout vers une copie archive.org (state.resolved)
    await post("/api/player/play", {
      queue: [{
        id: "sp870", title: "Never Gonna Give You Up", artist: "Rick Astley", album: "",
        album_artist: "Rick Astley", duration_secs: 213, track_number: null, disc_number: null,
        year: 1987, genre: null, uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT", source_id: "spotify",
        format: null, size_bytes: null, has_cover: false,
        cover_url: "/icon-192.png",
        external_url: "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
      }],
      index: 0,
    });
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    // panneau Infos : bloc « Source » avec le lien de la copie jouée (#870)
    await page.locator("footer.player .cover").click();
    await page.locator(".np-tab", { hasText: "Infos" }).click();
    await page.locator(".np-panel a[title='Ouvrir la copie dans un onglet']").first()
      .waitFor({ state: "visible", timeout: 5000 }).catch(() => {});
    await page.waitForTimeout(400);
    await page.screenshot({ path: join(OUT, "issue-870-infos.png") });
    // menu « Choisir une autre vidéo » : bouton d'ouverture par copie (#870)
    await page.locator(".np-close").click().catch(() => {});
    await page.locator(".nav-item", { hasText: "File d'attente" }).click();
    await page.locator('button[aria-label="Choisir une autre vidéo"]').first()
      .click({ timeout: 5000 }).catch(() => {});
    await page.locator(".ctx-menu .ctx-item", { hasText: "YouTube" }).first()
      .waitFor({ state: "visible", timeout: 5000 }).catch(() => {});
    await page.waitForTimeout(500);
  },
  // #844 — Réglages → Sources : ordre de recherche des flux (liste réordonnable).
  // Avant (main) la ligne n'existe pas : la capture est centrée sur la ligne
  // « Vérification périodique des sources ». Après : archive.org est remonté
  // devant Tidal pour montrer le réordonnancement.
  844: async (page) => {
    await post("/api/__test/reset");
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator(".nav-item", { hasText: "Réglages" }).first().click();
    await page.locator(".topbar-title").first().waitFor({ state: "visible" });
    const group = page.locator(".set-group", { has: page.locator(".set-group-title", { hasText: /^Sources$/ }) }).first();
    if (!(await group.evaluate((el) => el.classList.contains("open")))) {
      await group.locator(".set-group-head").first().click();
    }
    const up = page.getByRole("button", { name: "Monter archive.org" });
    if (await up.count()) await up.click();
    const row = page.locator(".set-row", { hasText: "Ordre de recherche des flux" });
    const target = (await row.count()) ? row.first() : page.locator(".set-row", { hasText: "Vérification périodique des sources" }).first();
    await target.evaluate((el) => el.scrollIntoView({ block: "center" }));
    await page.waitForTimeout(600);
  },
  // #672 — Now playing on a live stream with an ICY title. Before (main) only a
  // badge with the raw title; after: parsed artist/title and a search action.
  672: async (page) => {
    await post("/api/__test/reset");
    await post("/api/__test/live", {});
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await page.locator("footer.player .cover").click();
    const panel = page.locator(".np-panel");
    await panel.waitFor({ state: "visible" });
    await page.waitForTimeout(500);
    const lyrics = panel.locator(".np-tab", { hasText: "Paroles" });
    if (await lyrics.count()) {
      await lyrics.click();
      await panel.locator(".np-lyrics .line").first().waitFor();
      await page.waitForTimeout(500); // tab transition
      await page.screenshot({ path: `${OUT}/issue-672-lyrics.png` });
      await panel.locator(".np-tab", { hasText: "Radio" }).click();
    }
    const desktop = page.viewportSize();
    await page.setViewportSize({ width: 390, height: 844 });
    await page.waitForTimeout(500);
    await page.screenshot({ path: `${OUT}/issue-672-mobile.png` });
    await page.setViewportSize(desktop);
    await page.waitForTimeout(500);
  },
  // #898 — PWA install offer. Before (main): a floating pill over the play button on
  // Android and on a computer, nothing on iOS. After: one line under the header that
  // can be closed, nothing on a computer, and an entry in Settings > System.
  898: async (page) => {
    await post("/api/__test/reset");
    const phone = async (device) => {
      const { defaultBrowserType: _engine, ...descriptor } = devices[device];
      const ctx = await page.context().browser().newContext({ ...descriptor, viewport: { width: 390, height: 844 }, serviceWorkers: "block" });
      const p = await ctx.newPage();
      await p.goto(BASE + "/", { waitUntil: "networkidle" });
      return p;
    };
    // Chromium only fires it on a secure, installable page the user has engaged with.
    const offer = (p) => p.evaluate(() => window.dispatchEvent(Object.assign(new Event("beforeinstallprompt", { cancelable: true }), {
      prompt: async () => {}, userChoice: new Promise(() => {}),
    })));
    const snap = async (p, name) => {
      await p.waitForTimeout(500);
      await p.screenshot({ path: join(OUT, `issue-898-${name}.png`) });
    };
    const settings = async (p) => {
      await p.evaluate(() => [...document.querySelectorAll(".nav-item")].find((el) => el.textContent.trim().startsWith("Réglages")).click());
      const row = p.locator(".set-row", { hasText: "Installer l'app" });
      const target = (await row.waitFor({ timeout: 2000 }).then(() => true, () => false)) ? row : p.locator(".set-row", { hasText: "Nom de l'appareil" });
      await target.evaluate((el) => el.scrollIntoView({ block: "center" }));
    };
    const close = async (p) => {
      const x = p.locator(".install-line .icon-btn");
      if (await x.count()) await x.click();
    };

    const android = await phone("Pixel 7");
    await offer(android);
    await snap(android, "android");
    await close(android);
    await snap(android, "android-closed");
    await settings(android);
    await snap(android, "android-settings");
    await android.context().close();

    const ios = await phone("iPhone 13");
    await snap(ios, "ios");
    await close(ios);
    await settings(ios);
    await snap(ios, "ios-settings");
    await ios.context().close();

    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    await offer(page);
    await snap(page, "desktop");
    await settings(page);
  },
  // #900 — light theme with the default gold accent: before, the pale gold of the
  // dark theme (chip, playing row, seek fill, tab, focus ring); after, the gold of
  // theme-light.css. The dark captures must not change. One PNG per theme, width
  // and view; issue-900.png is the light theme with a pale yellow custom accent.
  900: async (page) => {
    const appearance = (theme, accent) => fetch(`${BASE}/api/settings`, {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ appearance: { theme, accent, language: "fr", background: null } }),
    });
    const shot = async (name) => {
      await page.waitForTimeout(500);
      await page.screenshot({ path: join(OUT, `issue-900-${name}.png`) });
    };
    const openQueue = async () => {
      await page.locator(".nav-item", { hasText: "File d'attente" }).click();
      await page.locator("table.tracks tr.playing").first().waitFor();
      await page.locator('footer.player input[type="range"][aria-label="Progression"]').fill("90");
    };
    // openHome resets the mock, appearance included: apply the theme after it.
    const openThemed = async (theme, accent) => {
      await openHome(page);
      await appearance(theme, accent);
      await page.reload({ waitUntil: "networkidle" });
    };
    for (const theme of ["light", "dark"]) {
      await page.setViewportSize({ width: 1440, height: 900 });
      await openThemed(theme, "#D4AF37");
      await openQueue();
      await shot(`${theme}-desktop-queue`);
      await page.locator("footer.player .cover[role='button']").click();
      await page.locator(".np-panel .np-cover").waitFor();
      await shot(`${theme}-desktop-now-playing`);
      await page.keyboard.press("Escape");
      await page.locator(".nav-item", { hasText: "Recherche" }).first().click();
      await page.locator(".search-hero input").fill("a");
      await page.locator(".search-hero input").press("Enter");
      await page.locator(".cat-chips .chip-btn.active").waitFor();
      await page.keyboard.press("Tab"); // focus ring
      await shot(`${theme}-desktop-search`);
      await page.setViewportSize({ width: 390, height: 844 });
      await openThemed(theme, "#D4AF37");
      await shot(`${theme}-mobile-home`);
      await page.locator(".tab-item", { hasText: "File d'attente" }).click();
      await page.locator("table.tracks tr.playing").first().waitFor();
      await shot(`${theme}-mobile-queue`);
    }
    await page.setViewportSize({ width: 1440, height: 900 });
    await openThemed("light", "#fff3a0");
    await openQueue();
  },
  // #911 — Timon palette: the three views of the issue in the two built-in themes
  // (must not change) and in the two packs, with the default gold saved.
  // issue-911.png is the settings page with the pack selected.
  911: async (page) => {
    const hasPack = (await fetch(`${BASE}/api/packs/theme/timon.css`)).ok; // false on a build of main
    const shot = async (name) => {
      await page.waitForTimeout(500);
      await page.screenshot({ path: join(OUT, `issue-911-${name}.png`) });
    };
    const openThemed = async (theme) => {
      await openHome(page);
      await fetch(`${BASE}/api/settings`, {
        method: "PUT",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ appearance: { theme, accent: "#D4AF37", language: "fr", background: null } }),
      });
      await page.reload({ waitUntil: "networkidle" });
    };
    const openAppearance = async () => {
      const burger = page.locator(".topbar .nav-toggle");
      if (await burger.isVisible()) await burger.click();
      await page.locator(".nav-item", { hasText: "Réglages" }).click();
      const group = page.locator(".set-group", { hasText: "Apparence" });
      await group.locator(".set-group-head").click();
      await group.locator(".app-card.active").first().evaluate((el) => el.scrollIntoView({ block: "center" }));
      await page.mouse.move(0, 0);
    };
    const desktop = { width: 1440, height: 900 };
    for (const theme of ["dark", "light", ...(hasPack ? ["timon", "timon-light"] : [])]) {
      for (const [size, viewport] of [["desktop", desktop], ["mobile", { width: 390, height: 844 }]]) {
        await page.setViewportSize(viewport);
        await openThemed(theme);
        await shot(`${theme}-${size}-home`);
        await page.locator("footer.player .cover[role='button']").click();
        await page.locator(".np-panel .np-cover").waitFor();
        await shot(`${theme}-${size}-now-playing`);
        await page.keyboard.press("Escape");
        await openAppearance();
        await shot(`${theme}-${size}-settings`);
      }
    }
    await page.setViewportSize(desktop);
    await openThemed(hasPack ? "timon" : "dark");
    await openAppearance();
  },
  // #951 — the band behind the page title follows the theme: Home and Library, at
  // the top and scrolled, in every built-in theme picked from the settings page.
  // The player menu and the full-screen cover had the same kind of fixed ground.
  951: async (page) => {
    const shot = async (name) => {
      await page.mouse.move(0, 0);
      await page.waitForTimeout(700);
      await page.screenshot({ path: join(OUT, `issue-951-${name}.png`), animations: "disabled" });
    };
    const go = async (label) => {
      const burger = page.locator(".topbar .nav-toggle");
      if (await burger.isVisible()) await burger.click();
      await page.locator(".nav-item", { hasText: label }).first().click();
    };
    const scroll = (top) => page.locator(".content").evaluate((el, y) => el.scrollTo({ top: y, behavior: "instant" }), top);
    const pick = async (label) => {
      await go("Réglages");
      const group = page.locator(".set-group", { hasText: "Apparence" });
      await group.locator(".app-card").first().or(group.locator(".set-group-head")).first().waitFor();
      if (!(await group.locator(".app-card").first().isVisible())) await group.locator(".set-group-head").click();
      await group.locator(".app-card", { has: page.locator(".app-name", { hasText: new RegExp(`^${label}$`, "i") }) }).first().click();
      await page.waitForTimeout(800); // saved, then the pack stylesheet loads
    };
    const themes = [["dark", "Sombre"], ["light", "Clair"], ["aurora", "aurora"], ["classipod", "classipod"], ["timon", "timon"], ["timon-light", "timon-light"]];
    for (const [size, viewport] of [["desktop", { width: 1440, height: 800 }], ["mobile", { width: 390, height: 844 }]]) {
      await page.setViewportSize(viewport);
      await openHome(page);
      await fetch(`${BASE}/api/settings`, {
        method: "PUT",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ appearance: { theme: "dark", accent: "#D4AF37", language: "fr", background: null } }),
      });
      await page.reload({ waitUntil: "networkidle" });
      for (const [theme, label] of themes) {
        await pick(label);
        for (const [view, title] of [["home", "Accueil"], ["library", "Bibliothèque"]]) {
          await go(title);
          await page.waitForLoadState("networkidle");
          await scroll(0);
          await shot(`${theme}-${size}-${view}-top`);
          await scroll(260);
          await shot(`${theme}-${size}-${view}-scrolled`);
          await scroll(0);
        }
        await page.locator('footer.player button[aria-label^="Plus d\'options"]').click();
        await shot(`${theme}-${size}-menu`);
        await page.locator(".menu-overlay").click({ position: { x: 5, y: 5 } });
        await page.locator("footer.player .cover[role='button']").click();
        await page.locator(".np-panel .np-cover").dblclick();
        await page.locator(".zen").waitFor();
        await shot(`${theme}-${size}-full-cover`);
        await page.keyboard.press("Escape");
        await page.locator(".zen").waitFor({ state: "detached" });
        await page.keyboard.press("Escape");
        await page.locator(".np-panel").waitFor({ state: "detached" });
      }
    }
    await page.setViewportSize({ width: 1440, height: 800 });
    await openHome(page);
    await pick("classipod");
    await go("Accueil");
    await scroll(260);
  },
  // #901 — outlined primary buttons: Home without a source, Remote access, Sources
  // and the Add-source modal (disabled, then hovered once it is filled), in the two
  // built-in themes at both sizes, then Sources on desktop with every theme pack.
  // issue-901.png is Sources in the dark theme.
  901: async (page) => {
    const shot = async (name) => {
      await page.waitForTimeout(500);
      await page.screenshot({ path: join(OUT, `issue-901-${name}.png`), animations: "disabled" });
    };
    const setTheme = async (theme) => {
      await fetch(`${BASE}/api/settings`, {
        method: "PUT",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ appearance: { theme, accent: "#D4AF37", language: "fr", background: null } }),
      });
      await page.reload({ waitUntil: "networkidle" });
    };
    const go = async (label) => {
      const burger = page.locator(".topbar .nav-toggle");
      if (await burger.isVisible()) await burger.click();
      await page.locator(".nav-item", { hasText: label }).first().click();
      await page.mouse.move(0, 0);
      await page.waitForLoadState("networkidle");
    };
    const add = page.getByRole("button", { name: "Ajouter une source" }).first();
    const desktop = { width: 1440, height: 900 };
    for (const [size, viewport] of [["desktop", desktop], ["mobile", { width: 390, height: 844 }]]) {
      await page.setViewportSize(viewport);
      for (const theme of ["dark", "light"]) {
        await post("/api/__test/reset");
        await page.goto(BASE + "/", { waitUntil: "networkidle" });
        await setTheme(theme);
        await add.evaluate((el) => el.scrollIntoView({ block: "center" })).catch(() => {}); // a server with sources has none
        await shot(`${theme}-${size}-home`);
        await go("Réglages");
        const group = page.locator(".set-group", { hasText: "Accès distant" });
        await group.locator(".set-group-head").click();
        await group.locator(".ra-steps").waitFor();
        await group.evaluate((el) => el.scrollIntoView({ block: "start" }));
        await shot(`${theme}-${size}-remote-access`);
        await openHome(page);
        await setTheme(theme);
        await go("Sources");
        await shot(`${theme}-${size}-sources`);
        await add.click();
        const modal = page.locator(".modal");
        const save = modal.locator(".modal-foot .btn:not(.ghost)");
        await save.scrollIntoViewIfNeeded();
        await page.mouse.move(0, 0);
        await shot(`${theme}-${size}-modal-disabled`);
        for (const input of await modal.locator('input[type="text"]').all()) await input.fill("192.0.2.10");
        await save.scrollIntoViewIfNeeded();
        await save.hover();
        await shot(`${theme}-${size}-modal-hover`);
        await page.keyboard.press("Escape");
      }
    }
    await page.setViewportSize(desktop);
    for (const theme of ["aurora", "classipod", "timon", "timon-light", "dark"]) {
      await openHome(page);
      await setTheme(theme);
      await go("Sources");
      await shot(`${theme}-desktop-sources`);
    }
  },
});
