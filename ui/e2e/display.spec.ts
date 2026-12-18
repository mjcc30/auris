import { expect, test, type Page } from "@playwright/test";

// #787 — full-screen display mode on a tablet (iPad Air 2 report): the exit
// button was pushed off-screen by an over-wide control row, and an iPad has no
// Escape key. The close button and the "⋮" menu must stay inside the viewport.

async function openDisplay(page: Page) {
  await page.request.post("/api/__test/reset");
  await page.goto("/");
  await page.locator('footer.player button[aria-label^="Plus d\'options"]').click();
  await page.locator(".more-item", { hasText: "Affichage plein écran" }).click();
  await expect(page.locator(".display")).toBeVisible();
}

async function inViewport(page: Page, selector: string) {
  const r = await page.locator(selector).boundingBox();
  const vp = page.viewportSize()!;
  expect(r, `${selector} absent`).not.toBeNull();
  expect(r!.x).toBeGreaterThanOrEqual(0);
  expect(r!.y).toBeGreaterThanOrEqual(0);
  expect(r!.x + r!.width, `${selector} cut off on the right`).toBeLessThanOrEqual(vp.width);
  expect(r!.y + r!.height, `${selector} cut off at the bottom`).toBeLessThanOrEqual(vp.height);
}

for (const [name, viewport] of [
  ["iPad portrait (barres Safari)", { width: 768, height: 950 }],
  ["iPad paysage", { width: 1024, height: 768 }],
  ["téléphone", { width: 390, height: 664 }],
] as const) {
  test.describe(`Mode affichage — ${name} (#787)`, () => {
    test.use({ viewport });

    test("la croix et les contrôles tiennent dans l'écran, la croix quitte le mode", async ({ page }) => {
      await openDisplay(page);
      await inViewport(page, ".display-close");
      await inViewport(page, ".display-more");
      await inViewport(page, ".display-controls");
      await page.locator(".display-close").click();
      await expect(page.locator(".display")).toHaveCount(0);
      await expect(page.locator("footer.player")).toBeVisible();
    });

    test("le menu ⋮ donne le son et le volume", async ({ page }) => {
      await openDisplay(page);
      await page.locator(".display-more").click();
      const menu = page.locator(".display .more-menu");
      await expect(menu).toBeVisible();
      await inViewport(page, ".display .more-menu");
      const before = (await (await page.request.get("/api/state")).json()).volume as number;
      await menu.getByRole("button", { name: "Volume +" }).click();
      await expect.poll(async () => (await (await page.request.get("/api/state")).json()).volume).toBe(Math.min(100, before + 5));
      await expect(menu.getByRole("button", { name: /Couper le son|Réactiver le son/ })).toBeVisible();
    });
  });
}
