import { expect, test } from "@playwright/test";

// Scénarios BDD sur la radio web (flux live) : StreamTitle, badge EN DIRECT,
// enregistrement « à l'ancienne » (découpe auto par morceau).

test.describe("radio web (flux live)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("flux live : StreamTitle affiché + badge EN DIRECT + enregistrement", async ({ page }) => {
    await test.step("Given un flux live en cours (hook de test)", async () => {
      await page.request.post("/api/__test/live");
      await expect(page.locator("footer.player .meta .title")).toContainText("Radio Test");
    });

    await test.step("Then le StreamTitle remplace l'artiste dans le lecteur", async () => {
      await expect(page.locator("footer.player .meta .artist")).toContainText("Artiste Live — Morceau Live");
    });

    await test.step("And le badge « EN DIRECT » s'affiche dans la barre de progression", async () => {
      await expect(page.locator("footer.player .seek .badge.live")).toContainText("EN DIRECT");
    });

    await test.step("And la file affiche la pastille EN DIRECT sur la radio", async () => {
      await page.locator(".nav-item", { hasText: "File d'attente" }).click();
      await expect(page.locator("table.tracks .pill.live")).toContainText("EN DIRECT");
    });

    await test.step("When je clique sur « Enregistrer la radio en cours »", async () => {
      await page.locator('footer.player button[title^="Enregistrer la radio"]').click();
    });

    await test.step("Then le bouton devient « Arrêter l'enregistrement »", async () => {
      await expect(page.locator('footer.player button[title="Arrêter l\'enregistrement"]')).toBeVisible();
    });

    await test.step("When j'arrête l'enregistrement", async () => {
      await page.locator('footer.player button[title="Arrêter l\'enregistrement"]').click();
    });

    await test.step("Then le bouton redevient « Enregistrer la radio en cours »", async () => {
      await expect(page.locator('footer.player button[title^="Enregistrer la radio"]')).toBeVisible();
    });
  });
});
