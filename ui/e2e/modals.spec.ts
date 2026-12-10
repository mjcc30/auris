import { expect, test } from "@playwright/test";

// Modales façon Nova (#434) : scrim rgba(8,8,7,.8) partagé (.modal-bg),
// carte radius 24px + ombre, pied en colonne avec primaire pleine largeur en
// bas. Le ContextMenu ancré en est exclu (menu, pas modale).

async function openPlaylistModal(page: import("@playwright/test").Page) {
  await page.request.post("/api/__test/reset");
  // le mock ne reset pas settings : on repart d'un thème sombre connu
  // (sinon un spec d'apparence ayant laissé « system »/« light » casse le scrim)
  await page.request.put("/api/settings", {
    data: { appearance: { theme: "dark", background: null, accent: "#D4AF37", language: "fr", theme_settings: {}, text_scale: "default", calm_player: true } },
  });
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Listes de lecture" }).click();
  await page.locator(".btn", { hasText: "Nouvelle liste" }).first().click();
  await expect(page.locator(".modal-bg .modal")).toBeVisible();
}

test.describe("Modales façon Nova (#434)", () => {
  test("scrim rgba(8,8,7,.8) + carte radius 24px, boutons pleine largeur, primaire en bas (desktop)", async ({ page }) => {
    await openPlaylistModal(page);

    const scrim = await page.locator(".modal-bg").evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(scrim).toBe("rgba(8, 8, 7, 0.8)");

    const modal = page.locator(".modal-bg .modal");
    const radius = await modal.evaluate((el) => getComputedStyle(el).borderTopLeftRadius);
    expect(radius).toBe("24px");

    const foot = modal.locator(".modal-foot");
    const btns = foot.locator(".btn");
    await expect(btns).toHaveCount(2); // Annuler (ghost) + Créer (primaire)
    const ghost = btns.nth(0);
    const primary = btns.nth(1);
    // pleine largeur : le primaire occupe toute la largeur du pied (comme le
    // secondaire), donc quasiment toute la largeur de la carte (moins padding
    // et éventuellement la scrollbar verticale de la modale)
    const modalBox = await modal.boundingBox();
    const primaryBox = await primary.boundingBox();
    const ghostBox = await ghost.boundingBox();
    const pad = await modal.evaluate((el) => parseFloat(getComputedStyle(el).paddingLeft));
    expect(Math.abs(primaryBox!.width - ghostBox!.width)).toBeLessThan(2);
    expect(primaryBox!.width).toBeGreaterThan(modalBox!.width - 2 * pad - 20);
    // primaire (non ghost) rendu sous le secondaire
    expect(primaryBox!.y).toBeGreaterThan(ghostBox!.y);
    // fermeture Échap
    await page.keyboard.press("Escape");
    await expect(modal).toHaveCount(0);
  });

  test("modale pleine largeur en mobile 412px, scrim + radius conservés", async ({ page }) => {
    await page.setViewportSize({ width: 412, height: 800 });
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    // à 412px la nav est un tiroir : clic DOM comme e2e/tokens.spec.ts
    await page.evaluate(() => {
      const items = Array.from(document.querySelectorAll(".nav-item")) as HTMLElement[];
      const it = items.find((el) => el.textContent && el.textContent.trim().startsWith("Listes de lecture"));
      if (it) it.click();
    });
    await page.waitForTimeout(400);
    await page.locator(".btn", { hasText: "Nouvelle liste" }).first().click();
    const modal = page.locator(".modal-bg .modal");
    await expect(modal).toBeVisible();

    const scrim = await page.locator(".modal-bg").evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(scrim).toBe("rgba(8, 8, 7, 0.8)");

    const radius = await modal.evaluate((el) => getComputedStyle(el).borderTopLeftRadius);
    expect(radius).toBe("24px");

    const modalBox = await modal.boundingBox();
    const primary = modal.locator(".modal-foot .btn").nth(1);
    const primaryBox = await primary.boundingBox();
    const pad = await modal.evaluate((el) => parseFloat(getComputedStyle(el).paddingLeft));
    expect(primaryBox!.width).toBeGreaterThan(modalBox!.width - 2 * pad - 20);
    expect(primaryBox!.width).toBeLessThanOrEqual(modalBox!.width);
  });
});
