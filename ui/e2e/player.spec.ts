import { expect, test } from "@playwright/test";

// Scénarios e2e écrits en style BDD : chaque test.step est un Given / When / Then.
// Lisible par tout le monde sans la machinerie .feature (cucumber / playwright-bdd),
// qu'on pourra ajouter plus tard si des non-devs doivent éditer les scénarios.

test.describe("lecteur (contre backend mock)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
  });

  test("next / prev parcourent la file d'attente", async ({ page }) => {
    await test.step("Given une file de 3 titres en lecture, le titre 1 est affiché", async () => {
      await page.goto("/");
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
    });

    await test.step("When je clique sur « Suivant »", async () => {
      await page.locator('footer.player button[title="Suivant"]').click();
    });

    await test.step("Then le titre 2 s'affiche dans le lecteur", async () => {
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Deux");
    });

    await test.step("When je clique sur « Précédent »", async () => {
      await page.locator('footer.player button[title="Précédent"]').click();
    });

    await test.step("Then le titre 1 revient", async () => {
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
    });
  });

  test("cliquer une ligne de la file relance la lecture à partir de ce titre", async ({ page }) => {
    await test.step("Given la vue File d'attente ouverte avec 3 lignes", async () => {
      await page.goto("/");
      await page.locator(".nav-item", { hasText: "File d'attente" }).click();
      await expect(page.locator(".topbar-title")).toContainText("File d'attente");
      await expect(page.locator("table.tracks tbody tr")).toHaveCount(3);
    });

    await test.step("When je clique sur la 3e ligne", async () => {
      await page.locator("table.tracks tbody tr").nth(2).click();
    });

    await test.step("Then le lecteur affiche le 3e titre", async () => {
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Trois");
    });
  });

  test("le bouton répéter cycle off → all → one", async ({ page }) => {
    await test.step("Given le lecteur affiché (répéter = off)", async () => {
      await page.goto("/");
      const btn = page.locator('footer.player button[title="Répéter"]');
      await expect(btn).not.toHaveClass(/active/);
    });

    await test.step("When je clique une fois", async () => {
      await page.locator('footer.player button[title="Répéter"]').click();
      await expect(page.locator('footer.player button[title="Répéter"]')).toHaveClass(/active/);
    });

    await test.step("When je clique encore deux fois (all → one → off)", async () => {
      const btn = page.locator('footer.player button[title="Répéter"]');
      await btn.click();
      await expect(btn).toHaveClass(/active/);
      await btn.click();
      await expect(btn).not.toHaveClass(/active/);
    });
  });
});
