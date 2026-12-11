import { expect, test } from "@playwright/test";

// #169 — panneau « Lecture en cours » : sans pochette, le visuel par défaut est
// un dégradé accent + icône (classe .nocover), plus de grande surface sombre vide.

test.describe("Panneau Lecture en cours (#169)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("sans pochette, l'onglet Pochette affiche le dégradé .nocover", async ({ page }) => {
    // le mock joue tracks[0] (has_cover: false) : ouvrir le panneau via la pochette
    await page.locator("footer.player .cover").click();
    const panel = page.locator(".np-panel");
    await expect(panel).toHaveCount(1);
    // onglet Pochette actif par défaut
    await expect(panel.locator(".np-tab.active")).toHaveText("Pochette");
    const cover = panel.locator(".np-cover");
    await expect(cover).toHaveCount(1);
    await expect(cover).toHaveClass(/nocover/);
    await expect(cover.locator("img")).toHaveCount(0);
    // le dégradé accent est bien appliqué (background non uniforme)
    const bg = await cover.evaluate((el) => getComputedStyle(el).backgroundImage);
    expect(bg).toContain("gradient");
  });

  test("double-clic sur la pochette du panneau -> vue zen plein écran, Échap/clic/Entrée pour quitter (#214)", async ({ page }) => {
    await page.locator("footer.player .cover[role='button']").click();
    const cover = page.locator(".np-cover");
    await expect(cover).toBeVisible();
    await cover.dblclick();
    const zen = page.locator(".zen");
    await expect(zen).toBeVisible();
    await expect(zen).toHaveAttribute("role", "dialog");
    await expect(zen.locator(".zen-title")).toContainText("Morceau Un");
    await expect(zen.locator(".zen-seek input")).toBeVisible();
    // Échap quitte
    await page.keyboard.press("Escape");
    await expect(zen).toHaveCount(0);
    // clavier : Entrée sur la cover rouvre la vue zen, un clic la referme
    await cover.focus();
    await page.keyboard.press("Enter");
    await expect(zen).toBeVisible();
    await zen.click();
    await expect(zen).toHaveCount(0);
  });
});
