import { expect, test } from "@playwright/test";

// #668 — « Lire sur… » : les autres appareils où Auris est ouvert, et la
// bascule de la lecture vers l'un d'eux (ou vers le DAC du serveur).

async function openPlayOn(page: import("@playwright/test").Page) {
  await page.locator('footer.player button[aria-label^="Plus d\'options"]').click();
  await page.locator(".more-item", { hasText: "Lire sur" }).click();
  await page.locator(".output-menu").waitFor();
}

test.describe("Lire sur… — autres appareils (#668)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("liste les appareils ouverts et y bascule la lecture", async ({ page }) => {
    await openPlayOn(page);
    await page.locator(".out-tile", { hasText: "Autres dispositifs" }).click();
    const menu = page.locator(".output-menu");
    await expect(menu.locator(".more-item", { hasText: "Sortie du serveur (DAC) ✓" })).toBeVisible();
    await expect(menu.locator(".more-item", { hasText: "Chrome · Android" })).toBeVisible();
    await menu.locator(".more-item", { hasText: "Safari · iPad" }).click();
    await expect(page.locator(".output-menu")).toHaveCount(0);
    const c = await (await page.request.get("/api/player/clients")).json();
    expect(c.target).toBe("mock-ipad");

    // reopened: the iPad is the output, this browser is not playing
    await openPlayOn(page);
    await expect(page.locator(".out-tile", { hasText: "Jouer ici" })).toBeVisible();
    // the device list stays unfolded, like the Cast list
    await expect(page.locator(".output-menu .more-item", { hasText: "Safari · iPad ✓" })).toBeVisible();
  });

  test("« Jouer ici » vise cet onglet, retour au DAC ensuite", async ({ page }) => {
    await openPlayOn(page);
    await page.locator(".out-tile", { hasText: "Jouer ici" }).click();
    const me = await page.evaluate(() => sessionStorage.getItem("auris.device"));
    expect(me).toMatch(/^[0-9a-f]{24}$/);
    await expect.poll(async () => (await (await page.request.get("/api/player/clients")).json()).target).toBe(me);

    await openPlayOn(page);
    await page.locator(".out-tile", { hasText: "Ce navigateur ✓" }).click();
    await expect.poll(async () => (await (await page.request.get("/api/player/clients")).json()).target).toBeNull();
  });
});
