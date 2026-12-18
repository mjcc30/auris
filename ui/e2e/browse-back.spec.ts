import { expect, type Page, test } from "@playwright/test";

// #671 — Browse has a Back button, like Library: from an item opened in the
// search results, it shows the search again (same query, filter, results).

const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "mock-archive", name: "archive.org", enabled: true, kind: "archive" },
];

async function openItemFromSearch(page: Page) {
  await page.locator(".nav-item", { hasText: "Recherche" }).click();
  const hero = page.locator(".search-hero input");
  await hero.fill("metallica");
  await hero.press("Enter");
  await page.locator(".chips .chip-btn", { hasText: "archive.org" }).click();
  await expect(page.locator(".chips .chip-btn.active")).toHaveText("archive.org");
  await page.locator("tr.link", { hasText: "Ride The Lightning (Album)" }).click();
  await expect(page.getByText("01 - Fight Fire With Fire.flac")).toBeVisible();
}

async function expectSearchRestored(page: Page) {
  await expect(page.locator(".topbar-title")).toHaveText("Recherche");
  await expect(page.locator(".search-hero input")).toHaveValue("metallica");
  await expect(page.locator(".chips .chip-btn.active")).toHaveText("archive.org");
  await expect(page.locator("tr.link", { hasText: "Ride The Lightning (Album)" })).toBeVisible();
}

test.describe("Back button in Browse (#671)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
    await page.goto("/");
  });

  test("Back returns to the search with its query, filter and results", async ({ page }) => {
    await openItemFromSearch(page);
    await page.locator(".toolbar").getByRole("button", { name: "Retour" }).click();
    await expectSearchRestored(page);
  });

  test("the browser Back does the same", async ({ page }) => {
    await openItemFromSearch(page);
    await page.goBack();
    await expectSearchRestored(page);
  });

  test("without a search, Back goes up one folder, then to all sources", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Parcourir" }).first().click();
    await page.locator(".content .card", { hasText: "archive.org" }).first().click();
    await page.locator(".content .card", { hasText: "Ride The Lightning" }).first().click();
    await expect(page.getByText("01 - Fight Fire With Fire.flac")).toBeVisible();
    const back = page.locator(".toolbar").getByRole("button", { name: "Retour" });
    await back.click();
    await expect(page.locator(".content .card", { hasText: "Ride The Lightning" }).first()).toBeVisible();
    await back.click();
    await expect(page.locator(".content h2", { hasText: "Ma musique" })).toBeVisible();
    await expect(back).toHaveCount(0);
  });
});
