import { expect, test } from "@playwright/test";

// #192 — tampon de build : la sidebar affiche version + commit git du binaire,
// pour qu'une capture d'écran dise toujours quel build exact tourne.

test.describe("Tampon de build (#192)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("la sidebar affiche « v<version> · <commit> » issu de /api/system/info", async ({ page }) => {
    const sysinfo = page.locator(".sysinfo");
    await expect(sysinfo).toContainText("v0.9.0");
    await expect(sysinfo).toContainText("v0.8.0-12-g970d363");
    // le title (hover) porte le détail complet du build
    await expect(sysinfo).toHaveAttribute("title", /compilé le 2026-11-30 21:00 UTC/);
  });
});
