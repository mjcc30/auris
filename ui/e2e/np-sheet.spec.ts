import { expect, test } from "@playwright/test";

// #440 — audit Nova (Pixel 6 Pro) : à <880px le panneau « Lecture en cours »
// ne doit plus être un tiroir droit qui laisse voir la liste derrière, mais
// une bottom sheet pleine largeur couvrant la vue, avec backdrop et handle
// de fermeture. À 1440px le tiroir droit actuel est conservé.

test.describe("Panneau Lecture en cours — bottom sheet mobile #440", () => {

  test.beforeEach(async ({ page }) => {

    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("mobile 412px : bottom sheet pleine largeur ancrée en bas, backdrop, fermeture via handle", async ({ page }) => {

    await page.setViewportSize({ width: 412, height: 915 });
    // ouvre le panneau via la pochette de la barre de lecture
    await page.locator("footer.player .cover").click();
    const panel = page.locator(".np-panel");
    await expect(panel).toHaveCount(1);
    await expect(panel).toBeVisible();

    // la sheet couvre la vue : pleine largeur, collée en bas du viewport
    const box = await panel.boundingBox();
    expect(box, "panneau introuvable").not.toBeNull();
    expect(Math.round(box!.width)).toBe(412);
    expect(Math.round(box!.x)).toBe(0);
    expect(Math.round(box!.y + box!.height)).toBe(915);
    // position fixed (hors flux) + coins arrondis hauts
    const cs = await panel.evaluate((el) => {
      const s = getComputedStyle(el);
      return { position: s.position, radius: s.borderTopLeftRadius };
    });
    expect(cs.position).toBe("fixed");
    expect(cs.radius).toBe("18px");

    // le backdrop couvre tout l'écran derrière la sheet
    const backdrop = page.locator(".np-backdrop");
    await expect(backdrop).toBeVisible();
    const bb = await backdrop.boundingBox();
    expect(Math.round(bb!.width)).toBe(412);
    expect(Math.round(bb!.height)).toBe(915);

    // le handle ferme la sheet
    await page.locator(".np-handle").click();
    await expect(panel).toHaveCount(0);

    // réouverture + fermeture via le backdrop
    await page.locator("footer.player .cover").click();
    await expect(panel).toHaveCount(1);
    await backdrop.click({ position: { x: 20, y: 20 } });
    await expect(panel).toHaveCount(0);

    // réouverture + Échap (a11y #216)
    await page.locator("footer.player .cover").click();
    await expect(panel).toHaveCount(1);
    await page.keyboard.press("Escape");
    await expect(panel).toHaveCount(0);
  });

  test("desktop 1440px : tiroir droit conservé (pas de bottom sheet)", async ({ page }) => {

    await page.setViewportSize({ width: 1440, height: 900 });
    await page.locator("footer.player .cover").click();
    const panel = page.locator(".np-panel");
    await expect(panel).toHaveCount(1);

    const cs = await panel.evaluate((el) => getComputedStyle(el));
    expect(cs.position).not.toBe("fixed");

    // tiroir collé à droite, largeur 380px, pas de backdrop ni de handle
    const box = await panel.boundingBox();
    expect(Math.round(box!.x + box!.width)).toBe(1440);
    expect(Math.round(box!.width)).toBe(380);
    await expect(page.locator(".np-backdrop")).toBeHidden();
    await expect(page.locator(".np-handle")).toBeHidden();

    // fermeture via le bouton ✕ existant
    await panel.locator(".np-close").click();
    await expect(panel).toHaveCount(0);
  });
});
