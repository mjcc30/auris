import { expect, test } from "@playwright/test";

// #214 — mode « Calme » du lecteur (Calm Technology) : pendant la lecture, la
// barre se réduit après ~5 s d'inactivité (classe `calm` : ne restent que le
// titre, la progression, lecture/pause et le volume), tout mouvement ou touche
// la restaure ; l'option Réglages → Apparence permet de désactiver.
// + vue plein écran « zen » de la pochette (double-clic sur la cover du panneau
// « Lecture en cours », Échap/clic pour quitter).

test.describe("#214 — mode Calme du lecteur + pochette plein écran", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
  });

  test("6 s d'inactivité en lecture -> barre réduite, mouvement souris -> complète, touche -> complète", async ({ page }) => {
    const bar = page.locator("footer.player");
    await expect(bar).not.toHaveClass(/calm/);
    await page.waitForTimeout(6000);
    await expect(bar).toHaveClass(/calm/);
    // ce qui reste visible : titre, lecture/pause, volume
    await expect(bar.locator(".meta .title")).toBeVisible();
    await expect(bar.locator(".controls .play")).toBeVisible();
    await expect(bar.locator('.right input[type="range"]')).toBeVisible();
    // le reste du chrome est masqué
    await expect(bar.locator(".controls button:not(.play)").first()).toBeHidden();
    await expect(bar.locator(".right .icon-btn-out").first()).toBeHidden();
    // mouvement souris -> barre complète
    await page.mouse.move(500, 400);
    await expect(bar).not.toHaveClass(/calm/);
    await expect(bar.locator(".controls button:not(.play)").first()).toBeVisible();
    // rebelote : inactivité puis touche clavier (la barre ne doit jamais piéger le clavier)
    await page.waitForTimeout(6000);
    await expect(bar).toHaveClass(/calm/);
    await page.keyboard.press("Tab");
    await expect(bar).not.toHaveClass(/calm/);
  });

  test("option « Mode calme du lecteur » désactivée via Réglages -> jamais de réduction, persisté", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Réglages" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Réglages");
    await page.locator(".set-group-head", { hasText: "Apparence" }).click();
    const sw = page.getByLabel("Mode calme du lecteur");
    await expect(sw).toHaveAttribute("aria-checked", "true");
    await sw.click();
    await expect.poll(async () => (await (await page.request.get("/api/settings")).json()).appearance.calm_player).toBe(false);
    await page.goto("/");
    await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
    await page.waitForTimeout(6000);
    await expect(page.locator("footer.player")).not.toHaveClass(/calm/);
  });

  test("double-clic sur la pochette du panneau « Lecture en cours » -> vue zen plein écran, Échap/clic pour quitter", async ({ page }) => {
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
