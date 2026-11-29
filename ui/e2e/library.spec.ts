import { expect, test } from "@playwright/test";

// Scénarios BDD sur la navigation entre vues et la bibliothèque.

test.describe("navigation et bibliothèque", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
  });

  test("la vue Bibliothèque liste les titres et un clic lance la lecture depuis ce titre", async ({ page }) => {
    await test.step("Given la page d'accueil", async () => {
      await expect(page.locator(".topbar-title")).toContainText("Accueil");
    });

    await test.step("When j'ouvre la Bibliothèque", async () => {
      await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
      await expect(page.locator(".topbar-title")).toContainText("Bibliothèque");
    });

    await test.step("Then les 3 titres du mock sont listés", async () => {
      await expect(page.locator(".content table.tracks tbody tr")).toHaveCount(3);
    });

    await test.step("When je clique sur la 2e ligne", async () => {
      await page.locator(".content table.tracks tbody tr").nth(1).click();
    });

    await test.step("Then le lecteur affiche le 2e titre", async () => {
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Deux");
    });
  });
});
