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

  test("à 929px, les badges du lecteur ne recouvrent pas les contrôles (#368)", async ({ page }) => {

    await test.step("Given une lecture en cours à 929px de large", async () => {

      await page.setViewportSize({ width: 929, height: 900 });
      await page.goto("/");
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
    });

    await test.step("Then aucun badge de la barre droite ne chevauche un bouton de contrôle", async () => {

      const overlap = await page.evaluate(() => {
        const buttons = [...document.querySelectorAll("footer.player .controls button")].map((b) => b.getBoundingClientRect());
        return [...document.querySelectorAll("footer.player .right .badge")].some((badge) => {
          const r = badge.getBoundingClientRect();
          return r.width > 0 && buttons.some((b) => r.left < b.right && r.right > b.left && r.top < b.bottom && r.bottom > b.top);
        });
      });
      expect(overlap).toBe(false);
    });

    await test.step("When je clique sur « Pause »", async () => {

      await page.locator("footer.player button.play").click();
    });

    await test.step("Then la lecture passe en pause", async () => {

      await expect(page.locator("footer.player button.play")).toHaveAttribute("title", "Lecture");
    });
  });

  test("à 800px, le bouton « Suivant » reste cliquable (#368)", async ({ page }) => {

    await test.step("Given une lecture en cours à 800px de large", async () => {

      await page.setViewportSize({ width: 800, height: 900 });
      await page.goto("/");
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
    });

    await test.step("Then le centre du bouton « Suivant » est bien le bouton lui-même", async () => {

      const hit = await page.evaluate(() => {
        const b = document.querySelector('footer.player button[title="Suivant"]');
        if (!b) return "bouton-absent";
        const r = b.getBoundingClientRect();
        return document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)?.closest("button")?.getAttribute("title") ?? null;
      });
      expect(hit).toBe("Suivant");
    });

    await test.step("When je clique sur « Suivant »", async () => {

      await page.locator('footer.player button[title="Suivant"]').click();
    });

    await test.step("Then le titre 2 s'affiche dans le lecteur", async () => {

      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Deux");
    });
  });
});
