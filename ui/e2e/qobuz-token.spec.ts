import { expect, test } from "@playwright/test";

// #289 — Qobuz sans mot de passe (compte Google) : « Connecter » ouvre la modale
// de token de session ; un token valide (mock : « GOOD ») marque la source
// « Connecté », un token invalide affiche l'erreur dans la modale.

const QOBUZ = [{ id: "qobuz", name: "qobuz", enabled: true, kind: "qobuz", quality: "hires" }];

test.describe("Sources — token Qobuz (#289)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: QOBUZ, health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
  });

  test("coller un token valide connecte la source Qobuz", async ({ page }) => {
    test.setTimeout(60000);
    await page.getByRole("button", { name: "Connecter" }).click();
    const modal = page.locator(".oauth-modal");
    await expect(modal).toBeVisible();
    await expect(modal).toContainText("user_auth_token");
    await modal.locator("textarea").fill("GOOD");
    await modal.getByRole("button", { name: "Enregistrer le token" }).click();
    // la modale se ferme et le bouton de la ligne passe « Connecté » ; l'état OAuth
    // n'est rechargé que quand la liste des sources change (refresh toutes les 10 s dans App),
    // donc prévoir jusqu'à ~2 cycles de poll, surtout sur un runner CI chargé.
    await expect(page.getByRole("button", { name: "Connecté" })).toBeVisible({ timeout: 45000 });
  });

  test("token refusé : l'erreur reste visible dans la modale", async ({ page }) => {
    await page.getByRole("button", { name: "Connecter" }).click();
    const modal = page.locator(".oauth-modal");
    await modal.locator("textarea").fill("BAD");
    await modal.getByRole("button", { name: "Enregistrer le token" }).click();
    await expect(modal.locator(".error")).toContainText("token");
    await expect(modal).toBeVisible();
    // la source reste non connectée
    await expect(page.getByRole("button", { name: "Connecter" })).toBeVisible();
  });
});
