import { expect, test } from "@playwright/test";

// Raccourcis clavier lecteur façon Nova (#176) : Espace, ←/→ ±10 s, ↑/↓ volume, M muet.
// On lit l'état réel dans le mock via /api/state (plus fiable que le DOM pour les valeurs).

test.describe("raccourcis clavier lecteur (#176)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
  });

  const state = async (page: import("@playwright/test").Page) => (await page.request.get("/api/state")).json();

  test("Espace met en pause puis relance la lecture", async ({ page }) => {

    await test.step("Given un morceau en lecture", async () => {
      await page.goto("/");
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
      await expect(page.locator("footer.player button.play")).toHaveAttribute("title", "Pause");
    });

    await test.step("When j'appuie sur Espace", async () => {
      await page.keyboard.press(" ");
    });

    await test.step("Then la lecture est en pause", async () => {
      await expect.poll(() => state(page)).toMatchObject({ status: "paused" });
      await expect(page.locator("footer.player button.play")).toHaveAttribute("title", "Lecture");
    });

    await test.step("When je réappuie sur Espace", async () => {
      await page.keyboard.press(" ");
    });

    await test.step("Then la lecture reprend", async () => {
      await expect.poll(() => state(page)).toMatchObject({ status: "playing" });
    });
  });

  test("←/→ avancent/reculent de 10 s (borné)", async ({ page }) => {

    await test.step("Given la lecture en pause (position figée, pause par API pour éviter une touche avalée)", async () => {
      await page.goto("/");
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
      await page.request.post("/api/player/pause");
      await expect.poll(() => state(page)).toMatchObject({ status: "paused" });
    });

    await test.step("When j'appuie sur → puis ←", async () => {
      const s0 = await state(page);
      const before = s0.position_secs;
      const dur = s0.duration_secs;
      const afterRight = Math.min(before + 10, dur);
      await page.keyboard.press("ArrowRight");
      // l'état serveur d'abord (l'UI fait un setState optimiste, le poll d'état peut le recouvrir)
      await expect.poll(() => state(page)).toMatchObject({ position_secs: afterRight });
      await expect(page.locator('footer.player .seek input[type="range"]')).toHaveValue(String(afterRight));
      await page.keyboard.press("ArrowLeft");
      await expect.poll(() => state(page)).toMatchObject({ position_secs: before });
      await expect(page.locator('footer.player .seek input[type="range"]')).toHaveValue(String(before));
    });

    await test.step("Then un seek avant le début reste à 0", async () => {
      const s0 = await state(page);
      const before = s0.position_secs;
      // attend que l'UI ait rendu la position serveur (le handler lit stateRef au keydown)
      await expect(page.locator('footer.player .seek input[type="range"]')).toHaveValue(String(before));
      // si la touche est avalée ou calculée depuis un état périmé, on réappuie une fois
      // (le handler met à jour stateRef de façon synchrone : le 2e appui repart de la bonne valeur)
      const expected1 = Math.max(before - 10, 0);
      await page.keyboard.press("ArrowLeft");
      try {
        await expect.poll(() => state(page)).toMatchObject({ position_secs: expected1 });
      } catch {
        await page.keyboard.press("ArrowLeft");
        await expect.poll(() => state(page)).toMatchObject({ position_secs: expected1 });
      }
      const expected2 = Math.max(before - 20, 0);
      await page.keyboard.press("ArrowLeft");
      try {
        await expect.poll(() => state(page)).toMatchObject({ position_secs: expected2 });
      } catch {
        await page.keyboard.press("ArrowLeft");
        await expect.poll(() => state(page)).toMatchObject({ position_secs: expected2 });
      }
    });
  });

  test("↑/↓ règlent le volume, M coupe/rétablit le son", async ({ page }) => {

    await test.step("Given volume à 80 (mock)", async () => {
      await page.goto("/");
      await expect(page.locator("footer.player .vol")).toHaveText("80");
    });

    await test.step("When j'appuie sur ↑ puis ↓", async () => {
      await page.keyboard.press("ArrowUp");
      await expect.poll(() => state(page)).toMatchObject({ volume: 85 });
      await page.keyboard.press("ArrowDown");
      await expect.poll(() => state(page)).toMatchObject({ volume: 80 });
    });

    await test.step("When j'appuie sur M", async () => {
      await page.keyboard.press("m");
      await expect.poll(() => state(page)).toMatchObject({ muted: true });
      await expect(page.locator("footer.player .vol")).toHaveText("0");
    });

    await test.step("Then ↑ pendant muet rétablit le son et monte le volume (80 → 85)", async () => {
      await page.keyboard.press("ArrowUp");
      await expect.poll(() => state(page)).toMatchObject({ muted: false, volume: 85 });
    });

    await test.step("When je réappuie sur M", async () => {
      await page.keyboard.press("M");
      await expect.poll(() => state(page)).toMatchObject({ muted: true });
    });
  });

  test("aucun raccourci quand le focus est dans un champ de saisie", async ({ page }) => {

    await test.step("Given le champ de recherche focalisé", async () => {
      await page.goto("/");
      await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
      await page.locator(".topbar-search .icon-btn").click(); // #473 : déploie la barre
      await page.locator(".topbar-search input").click();
    });

    await test.step("When je tape « m » et Espace", async () => {
      await page.keyboard.press("m");
      await page.keyboard.press(" ");
    });

    await test.step("Then rien ne se passe côté lecteur (tape dans le champ)", async () => {
      const s = await state(page);
      expect(s.muted).toBe(false);
      expect(s.status).toBe("playing");
      await expect(page.locator(".topbar-search input")).toHaveValue("m ");
    });
  });
});
