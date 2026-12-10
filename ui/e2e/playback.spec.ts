import { expect, test } from "@playwright/test";

// Scénarios BDD sur les contrôles de lecture de base (pause, stop, vider la file).

test.describe("contrôles de lecture", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
  });

  test("pause puis reprise", async ({ page }) => {
    const playBtn = page.locator('footer.player .controls .play');
    await test.step("Given la lecture en cours (bouton « Pause » affiché)", async () => {
      await expect(playBtn).toHaveAttribute("title", "Pause");
    });
    await test.step("When je clique sur Pause", async () => {
      await playBtn.click();
    });
    await test.step("Then le bouton devient « Lecture »", async () => {
      await expect(playBtn).toHaveAttribute("title", "Lecture");
    });
    await test.step("When je clique à nouveau", async () => {
      await playBtn.click();
    });
    await test.step("Then la lecture reprend (« Pause » réapparaît)", async () => {
      await expect(playBtn).toHaveAttribute("title", "Pause");
    });
  });

  test("stop vide le lecteur", async ({ page }) => {
    await test.step("When je clique sur Stop", async () => {
      await page.locator('footer.player button[title="Stop"]').click();
    });
    await test.step("Then le lecteur affiche « Aucune lecture »", async () => {
      await expect(page.locator("footer.player .meta .title")).toContainText("Aucune lecture");
    });
  });

  test("vider la file d'attente", async ({ page }) => {
    await test.step("Given la file d'attente ouverte avec 3 titres", async () => {
      await page.locator(".nav-item", { hasText: "File d'attente" }).click();
      await expect(page.locator("table.tracks tbody tr")).toHaveCount(3);
    });
    await test.step("When je clique sur « Vider »", async () => {
      await page.locator("button", { hasText: "Vider" }).click();
    });
    await test.step("Then la file est vide", async () => {
      await expect(page.locator(".empty-state .empty-title")).toContainText("La file d'attente est vide.");
      await expect(page.locator("table.tracks tbody tr")).toHaveCount(0);
    });
  });
});
