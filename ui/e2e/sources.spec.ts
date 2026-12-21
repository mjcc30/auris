import { expect, test } from "@playwright/test";

// #170 — Sources : une source activée mais HS doit avoir son switch en bordure d'erreur.

const SOURCES = [
  { id: "mock-ok", name: "NAS OK", enabled: true, kind: "smb", host: "192.168.1.10" },
  { id: "mock-down", name: "YouTube HS", enabled: true, kind: "youtube" },
];

const HEALTH = {
  "mock-ok": { source_id: "mock-ok", ok: true, latency_ms: 87, bytes_read: 0, detail: "sonde OK", checked_at: 0 },
  "mock-down": { source_id: "mock-down", ok: false, latency_ms: null, bytes_read: null, detail: "binaire yt-dlp introuvable", checked_at: 0 },
};

test.describe("Sources — état visuel du switch (#170)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
  });

  test("le switch d'une source HS activée a la classe « down » et un title explicatif", async ({ page }) => {

    await test.step("Given deux sources activées, l'une HS", async () => {
      await expect(page.locator(".src-card")).toHaveCount(2);
    });

    await test.step("Then le switch de la source HS est en bordure d'erreur", async () => {
      const down = page.locator(".src-card", { hasText: "YouTube HS" }).locator(".switch");
      await expect(down).toHaveClass(/down/);
      await expect(down).toHaveAttribute("title", /Source en panne/);
      await expect(down).toHaveAttribute("title", /yt-dlp/);
    });

    await test.step("And le switch de la source OK n'a pas la classe « down »", async () => {
      const ok = page.locator(".src-card", { hasText: "NAS OK" }).locator(".switch");
      await expect(ok).not.toHaveClass(/down/);
    });
  });
});

// #290 — Tidal : connexion par redirection OAuth (bouton « Connecter » sur la carte).

const TIDAL = [{ id: "t1", name: "Tidal", enabled: true, kind: "tidal", quality: "lossless" }];

test.describe("Sources — OAuth Tidal (#290)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: TIDAL, health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
  });

  test("« Connecter » ouvre l'URL d'autorisation Tidal puis affiche « Connecté »", async ({ page }) => {
    const card = page.locator(".src-card", { hasText: "Tidal" });
    const btn = card.getByRole("button", { name: "Connecter" });
    await expect(btn).toBeVisible();

    const popup = page.waitForEvent("popup");
    await btn.click();
    const p = await popup;
    expect(p.url()).toContain("login.tidal.com/authorize");

    // le mock passe la source en « connectée » dès /oauth/start ; l'UI interroge le statut toutes les 2 s
    await expect(card.getByRole("button", { name: "Connecté" })).toBeVisible({ timeout: 15000 });
  });

  test("« Connecté » permet de se déconnecter", async ({ page }) => {
    const card = page.locator(".src-card", { hasText: "Tidal" });
    await card.getByRole("button", { name: "Connecter" }).click();
    const connected = card.getByRole("button", { name: "Connecté" });
    await expect(connected).toBeVisible({ timeout: 15000 });
    await connected.click();
    await expect(card.getByRole("button", { name: "Connecter" })).toBeVisible({ timeout: 15000 });
  });

  // #290 — session expirée (renouvellement auto refusé) : pastille + « Reconnecter »
  test("session expirée : pastille « Session expirée » et bouton « Reconnecter »", async ({ page }) => {
    await page.request.post("/api/__test/oauth-expire", { data: { id: "t1" } });
    await page.reload();
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
    const card = page.locator(".src-card", { hasText: "Tidal" });
    await expect(card.locator(".pill.warn")).toHaveText("Session expirée");
    const btn = card.getByRole("button", { name: "Reconnecter" });
    await expect(btn).toBeVisible();
    // « Reconnecter » relance le flux OAuth : la popup s'ouvre sur login.tidal.com
    const popup = page.waitForEvent("popup");
    await btn.click();
    expect((await popup).url()).toContain("login.tidal.com/authorize");
  });
});

// #151 — Source locale/USB : « Parcourir… » ouvre l'explorateur de dossiers
// hôte et « Choisir ce dossier » remplit le champ « Chemin du dossier ».

test.describe("Sources — explorateur de dossiers hôte (#151)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: [], health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
  });

  test("navigation dans les dossiers puis « Choisir ce dossier » remplit le chemin", async ({ page }) => {
    await page.getByRole("button", { name: "Ajouter une source" }).click();
    await expect(page.locator(".modal-head h2", { hasText: "Ajouter une source" })).toBeVisible();
    await page.getByRole("button", { name: "Parcourir…" }).click();

    const picker = page.locator(".modal-bg").last().locator(".modal");
    await expect(picker).toBeVisible();
    // racines : « / », entrer dans « / » révèle musique/nas
    await expect(picker.getByRole("button", { name: "/" })).toBeVisible();
    await picker.getByRole("button", { name: "/" }).click();
    await picker.getByRole("button", { name: "musique" }).click();
    await expect(picker.getByRole("button", { name: "rock" })).toBeVisible();
    // remonter d'un niveau puis redescendre
    await picker.getByRole("button", { name: "Haut" }).click();
    await expect(picker.getByRole("button", { name: "musique" })).toBeVisible();
    await picker.getByRole("button", { name: "musique" }).click();
    await picker.getByRole("button", { name: "Choisir ce dossier" }).click();

    const pathInput = page.locator(".modal").first().locator("label", { hasText: "Chemin du dossier" }).locator("input");
    await expect(pathInput).toHaveValue("/musique");
  });
});


// #314 — éditer une source relance la sonde : le badge HS ne doit pas survivre.

const NAS = [{ id: "nas", name: "musique", enabled: true, kind: "smb", host: "192.0.2.129", share: "musique" }];
const NAS_HS = { nas: { source_id: "nas", ok: false, latency_ms: null, bytes_read: null, detail: "délai dépassé", checked_at: 0 } };

test.describe("Sources — re-sonde après édition (#314)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: NAS, health: NAS_HS } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
  });

  test("éditer la source appelle /probe et le badge passe de HS à OK", async ({ page }) => {
    const card = page.locator(".src-card", { hasText: "musique" });
    await expect(card.locator(".pill.down")).toHaveText("HS");

    const probeReq = page.waitForRequest((r) => r.method() === "POST" && r.url().includes("/api/sources/nas/probe"));
    await card.locator('.icon-btn[title="Modifier"]').click();
    await expect(page.locator(".modal")).toContainText("Modifier « musique »");
    await page.locator(".modal-foot .btn", { hasText: "Enregistrer les modifications" }).click();
    await probeReq;

    await expect(card.locator(".pill.ok[title]")).toHaveText(/OK/);
  });
});
// #316 — YouTube : la modale d'ajout propose un sélecteur de qualité (itag)
// et le POST /api/sources transporte `quality`.
test.describe("Sources — YouTube : qualité réglable (#316)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/ytdlp/install", { data: {} }); // #875 — YouTube tab needs yt-dlp
    await page.request.post("/api/__test/mock-sources", { data: { sources: [], health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
    await page.getByRole("button", { name: "Ajouter une source" }).click();
    await expect(page.locator(".modal-head h2", { hasText: "Ajouter une source" })).toBeVisible();
    await page.locator(".seg-btn", { hasText: "YouTube (yt-dlp)" }).click();
  });

  test("sélecteur de qualité présent (défaut auto) et soumis dans le POST", async ({ page }) => {
    const modal = page.locator(".modal").first();
    const sel = modal.locator("label", { hasText: "Qualité audio" }).locator("select");
    await expect(sel).toBeVisible();
    await expect(sel).toHaveValue("auto");
    await sel.selectOption("251");
    const musicOnly = modal.locator('label.chk input[type="checkbox"]');
    await expect(musicOnly).toBeChecked(); // YouTube Music (audio tracks) by default — #316
    await modal.locator("label", { hasText: "Nom / alias" }).locator("input").fill("Ma chaîne YT");
    await page.getByRole("button", { name: "Ajouter la source" }).click();
    await expect.poll(async () => {
      const r = await page.request.get("/api/__test/last-source");
      return r.json();
    }).toMatchObject({ kind: "youtube", quality: "251", music_only: true, name: "Ma chaîne YT" });
  });
});

test.describe("Sources — réordonnancement drag & drop des lignes, sans flèches (#464)", () => {
  const THREE = [
    { id: "a", name: "Alpha", enabled: true, kind: "local", path: "/a" },
    { id: "b", name: "Beta", enabled: true, kind: "smb", host: "192.0.2.129", share: "b" },
    { id: "c", name: "Gamma", enabled: true, kind: "radio", url: "http://192.0.2.10/x.mp3" },
  ];

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: THREE, health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
    await page.waitForSelector(".src-card");
  });

  test("plus de flèches Monter/Descendre, lignes draggable", async ({ page }) => {
    await expect(page.locator('.src-card [title="Monter"]')).toHaveCount(0);
    await expect(page.locator('.src-card [title="Descendre"]')).toHaveCount(0);
    await expect(page.locator(".src-card").first()).toHaveAttribute("draggable", "true");
  });

  test("clavier : ↑ sur la 2ᵉ ligne la remonte en 1ʳᵉ position", async ({ page }) => {
    const rows = page.locator(".src-card");
    await expect(rows.nth(0).locator(".src-name")).toContainText("Alpha");
    await rows.nth(1).focus();
    await page.keyboard.press("ArrowUp");
    await expect(rows.nth(0).locator(".src-name")).toContainText("Beta");
    await expect(rows.nth(1).locator(".src-name")).toContainText("Alpha");
  });

  test("drag & drop : larguer la 3ᵉ ligne sur la 1ʳᵉ la place en tête", async ({ page }) => {
    await page.evaluate(() => {
      const cards = [...document.querySelectorAll(".src-card")];
      const dt = new DataTransfer();
      cards[2].dispatchEvent(new DragEvent("dragstart", { bubbles: true, dataTransfer: dt }));
      cards[0].dispatchEvent(new DragEvent("dragover", { bubbles: true, cancelable: true, dataTransfer: dt }));
      cards[0].dispatchEvent(new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer: dt }));
      cards[2].dispatchEvent(new DragEvent("dragend", { bubbles: true, dataTransfer: dt }));
    });
    const rows = page.locator(".src-card");
    await expect(rows.nth(0).locator(".src-name")).toContainText("Gamma");
    await expect(rows.nth(1).locator(".src-name")).toContainText("Alpha");
    await expect(rows.nth(2).locator(".src-name")).toContainText("Beta");
  });
});

test("Sources — l'onglet YouTube est masqué sans yt-dlp (#875)", async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.request.post("/api/__test/mock-sources", { data: { sources: [], health: {} } });
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Sources" }).click();
  await page.getByRole("button", { name: "Ajouter une source" }).click();
  await expect(page.locator(".seg-btn", { hasText: "Jamendo" })).toBeVisible();
  await expect(page.locator(".seg-btn", { hasText: "YouTube (yt-dlp)" })).toHaveCount(0);
});
