import { expect, test } from "@playwright/test";

// #755 — advanced archive.org search filters: shown for the archive source,
// sent to the server, and kept when coming back from an item (#671).

const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "mock-archive", name: "archive.org", enabled: true, kind: "archive" },
];

test.describe("archive.org search filters (#755)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const hero = page.locator(".search-hero input");
    await hero.fill("blue");
    await hero.press("Enter");
  });

  test("filters only appear once archive.org is the chosen source", async ({ page }) => {
    await expect(page.locator(".archive-filters")).toHaveCount(0);
    await page.locator(".chips .chip-btn", { hasText: "archive.org" }).click();
    await expect(page.locator(".archive-filters")).toBeVisible();
    await expect(page.locator("tr.link", { hasText: "(1974 · etree)" })).toBeVisible();
  });

  test("collection, year and format narrow the results", async ({ page }) => {
    await page.locator(".chips .chip-btn", { hasText: "archive.org" }).click();
    await page.getByLabel("Collection :").selectOption("hifidelity");
    await expect(page.locator("tr.link")).toHaveCount(1);
    await expect(page.locator("tr.link", { hasText: "Kind of Blue" })).toBeVisible();
    await page.getByRole("button", { name: "Réinitialiser les filtres" }).click();
    await page.getByLabel("Année de début").fill("1920");
    await page.getByLabel("Année de fin").fill("1930");
    await page.getByLabel("Année de fin").press("Enter");
    await expect(page.locator("tr.link", { hasText: "Early Blues 78s" })).toBeVisible();
    await expect(page.locator("tr.link")).toHaveCount(1);
  });

  test("filters survive the Back button from an item", async ({ page }) => {
    await page.locator(".chips .chip-btn", { hasText: "archive.org" }).click();
    await page.getByLabel("Format de fichier :").selectOption("flac");
    await page.locator("tr.link", { hasText: "Kind of Blue" }).click();
    await page.locator(".toolbar").getByRole("button", { name: "Retour" }).click();
    await expect(page.getByLabel("Format de fichier :")).toHaveValue("flac");
    await expect(page.locator("tr.link", { hasText: "Kind of Blue" })).toBeVisible();
  });
});
