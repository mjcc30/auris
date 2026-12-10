import { expect, test } from "@playwright/test";

// #429 — page « Recherche » dédiée : champ XL + dé + chips de sources,
// résultats groupés par type avec compteurs.

const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "mock-archive", name: "archive.org", enabled: true, kind: "http" },
  { id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" },
  { id: "mock-off", name: "Éteinte", enabled: false, kind: "usb" },
];

test.describe("Page Recherche dédiée (#429)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
    await page.goto("/");
  });

  test("entrée dédiée dans la sidebar, champ XL + dé, résultats groupés avec compteurs", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    await expect(page.locator(".topbar-title")).toHaveText("Recherche");

    const hero = page.locator(".search-hero input");
    await expect(hero).toBeVisible();
    await expect(hero).toHaveAttribute("aria-label", "Rechercher");
    await expect(page.locator('.search-hero button[title="Recherche aléatoire"]')).toBeVisible();

    // chips : toutes + 3 actives (la désactivée est masquée)
    const chips = page.locator(".chips .chip-btn");
    await expect(chips).toHaveCount(4);
    await expect(chips.nth(0)).toHaveText("Toutes les sources");

    await hero.fill("metallica");
    await hero.press("Enter");
    await expect(page.locator(".content h2", { hasText: "Sources externes (2)" })).toBeVisible();
    await expect(page.locator("tr.link", { hasText: "Ride The Lightning (Album)" })).toHaveCount(1);
  });

  test("un chip de source filtre la recherche sur cette source", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const hero = page.locator(".search-hero input");
    await hero.fill("metallica");
    await hero.press("Enter");
    await expect(page.locator(".content h2", { hasText: "Sources externes (2)" })).toBeVisible();

    await page.locator(".chips .chip-btn", { hasText: "archive.org" }).click();
    await expect(page.locator(".content h2", { hasText: "Sources externes (1)" })).toBeVisible();
    await expect(page.locator(".chips .chip-btn.active")).toHaveText("archive.org");
  });

  test("le dé lance une recherche aléatoire (titre de piste locale)", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    await page.locator('.search-hero button[title="Recherche aléatoire"]').click();
    const hero = page.locator(".search-hero input");
    await expect(hero).not.toHaveValue("");
    // mock : seul le groupe « sources » répond -> requête de piste locale = état vide explicite
    await expect(page.locator(".content .empty-state .empty-title")).toContainText("Aucun résultat");
  });
});
