import { expect, test } from "@playwright/test";

// #439 — quick actions épinglables sur l'Accueil (3 max, Nova-style) :
// épinglage d'une source depuis sa carte, d'une radio via le sélecteur
// « Épingler… », d'un dossier depuis le menu ⋮ de Parcourir ; persistance
// dans settings.home.quick_actions (PUT /api/settings).

const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "mock-nas", name: "NAS — FLAC", enabled: true, kind: "smb", host: "192.168.1.10" },
  { id: "mock-nas2", name: "NAS Bureau", enabled: true, kind: "smb", host: "192.168.1.11" },
  { id: "mock-usb", name: "Clé USB", enabled: true, kind: "usb" },
];

const APPEARANCE = { theme: "dark", background: null, accent: "#D4AF37", language: "fr", theme_settings: {}, text_scale: "default", calm_player: true };

test.describe("quick actions Accueil #439", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
    await page.request.put("/api/settings", { data: { appearance: APPEARANCE, home: { quick_actions: [] } } });
    await page.goto("/");
  });

  const qaRail = (page: import("@playwright/test").Page) =>
    page.locator(".rail-sec", { has: page.locator("h2", { hasText: "Actions rapides" }) });
  const srcRail = (page: import("@playwright/test").Page) =>
    page.locator(".rail-sec", { has: page.locator("h2", { hasText: "Vos sources" }) });
  const pinSource = async (page: import("@playwright/test").Page, name: string) => {
    await srcRail(page).locator(".card", { hasText: name }).locator(".pin-btn").click();
  };
  const settings = async (page: import("@playwright/test").Page) =>
    (await (await page.request.get("/api/settings")).json()).home.quick_actions as string[];

  test("épingler une source depuis sa carte → tuile + persistance + navigation", async ({ page }) => {
    await pinSource(page, "NAS — FLAC");
    const rail = qaRail(page);
    await expect(rail).toBeVisible();
    await expect(rail.locator(".card", { hasText: "NAS — FLAC" })).toHaveCount(1);
    expect(await settings(page)).toEqual(["source:mock-nas"]);
    // persistance après rechargement
    await page.reload();
    await expect(qaRail(page).locator(".card", { hasText: "NAS — FLAC" })).toHaveCount(1);
    // la tuile ouvre la source dans Parcourir
    await qaRail(page).locator(".card", { hasText: "NAS — FLAC" }).click();
    await expect(page.locator(".topbar-title")).toHaveText("Parcourir");
    await expect(page.locator(".content h1")).toContainText("NAS — FLAC");
  });

  test("3 max : la 4e épingle déclenche un toast et ne change rien", async ({ page }) => {
    await pinSource(page, "Ma musique (PC)");
    await pinSource(page, "NAS — FLAC");
    await pinSource(page, "NAS Bureau");
    await expect(qaRail(page).locator(".card:not(.qa-add)")).toHaveCount(3);
    await pinSource(page, "Clé USB");
    await expect(page.locator(".toast")).toContainText("3 actions rapides");
    expect(await settings(page)).toHaveLength(3);
    await expect(qaRail(page).locator(".card:not(.qa-add)")).toHaveCount(3);
  });

  test("décrocher depuis la tuile (épingle active) → rail masquée, settings vidées", async ({ page }) => {
    await pinSource(page, "NAS — FLAC");
    await qaRail(page).locator(".card", { hasText: "NAS — FLAC" }).locator(".pin-btn.on").click();
    // la rangée reste (carte « Épingler… »), mais plus aucune tuile épinglée
    await expect(qaRail(page).locator(".card:not(.qa-add)")).toHaveCount(0);
    await expect(qaRail(page).locator(".card.qa-add")).toContainText("0/3");
    expect(await settings(page)).toEqual([]);
  });

  test("épingler une radio via le sélecteur « Épingler… » → la tuile lance la radio", async ({ page }) => {
    await qaRail(page).locator(".card.qa-add").click();
    await expect(page.locator(".modal h2", { hasText: "Actions rapides" })).toBeVisible();
    await expect(page.locator(".qa-row", { hasText: "NAS — FLAC" })).toHaveCount(1);
    const radioRow = page.locator(".qa-row", { hasText: "Radio Test" });
    await radioRow.locator(".pin-btn").click();
    await expect(qaRail(page).locator(".card", { hasText: "Radio Test" })).toHaveCount(1);
    expect(await settings(page)).toEqual(["radio:radio-live"]);
    await page.keyboard.press("Escape"); // ferme le sélecteur
    await expect(page.locator(".modal")).toHaveCount(0);
    // la tuile lance la radio (mock : état live)
    await qaRail(page).locator(".card", { hasText: "Radio Test" }).click();
    const st = await (await page.request.get("/api/state")).json();
    expect(st.is_live).toBe(true);
  });

  test("épingler un dossier depuis le menu ⋮ de Parcourir → tuile « musique »", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.locator(".content .grid .card", { hasText: "Ma musique (PC)" }).click();
    const folder = page.locator(".content .grid .card", { hasText: "musique" });
    await folder.locator(".card-menu").click();
    await page.locator(".ctx-item", { hasText: "Épingler comme action rapide" }).click();
    expect(await settings(page)).toEqual(["folder:src://mock-local/musique/"]);
    await page.locator(".nav-item", { hasText: "Accueil" }).click();
    await expect(qaRail(page).locator(".card", { hasText: "musique" })).toHaveCount(1);
    // la tuile rouvre le dossier dans Parcourir
    await qaRail(page).locator(".card", { hasText: "musique" }).click();
    await expect(page.locator(".topbar-title")).toHaveText("Parcourir");
    await expect(page.locator(".content .grid .card, .browse-row", { hasText: "Morceau Deux.flac" }).first()).toBeVisible();
  });

  test("mobile 412px (Pixel 6 Pro) : la rangée Actions rapides reste utilisable", async ({ page }) => {
    await pinSource(page, "NAS — FLAC");
    await pinSource(page, "NAS Bureau");
    await page.setViewportSize({ width: 412, height: 915 });
    await page.reload();
    const rail = qaRail(page);
    await expect(rail).toBeVisible();
    await expect(rail.locator(".card:not(.qa-add)")).toHaveCount(2);
    await expect(rail.locator(".card.qa-add")).toBeVisible();
  });
});
