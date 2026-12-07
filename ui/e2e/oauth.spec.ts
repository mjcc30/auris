import { expect, test } from "@playwright/test";

// #290 — OAuth par redirection : « Connecter » ouvre l'URL d'autorisation dans un
// onglet ; si la popup est bloquée (about:blank), une modale affiche l'URL à copier
// et l'adresse de retour (redirect_uri) pour autoriser depuis un autre appareil.

const TIDAL = [{ id: "tidal", name: "tidal", enabled: true, kind: "tidal" }];

test.describe("Sources — OAuth Tidal (#290)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: TIDAL, health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
  });

  test("Connecter ouvre l'URL d'autorisation puis la source passe Connecté", async ({ page, context }) => {
    const popupPromise = context.waitForEvent("page", { timeout: 5000 });
    await page.getByRole("button", { name: "Connecter" }).click();
    const popup = await popupPromise;
    await popup.waitForLoadState();
    expect(popup.url()).toContain("login.tidal.com/authorize");
    expect(popup.url()).toContain("redirect_uri=");
    // le mock marque la source connectée après /oauth/start : le poll la voit
    await expect(page.getByRole("button", { name: "Connecté" })).toBeVisible({ timeout: 20000 });
  });

  test("popup bloquée (about:blank) : modale avec l'URL d'autorisation et le redirect_uri", async ({ page }) => {
    await page.addInitScript(() => { window.open = () => null; });
    await page.reload();
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
    await page.getByRole("button", { name: "Connecter" }).click();
    const modal = page.locator(".oauth-modal");
    await expect(modal).toBeVisible();
    await expect(modal.locator("input.oauth-url")).toHaveValue(/login\.tidal\.com\/authorize.*redirect_uri=/);
    await expect(modal).toContainText("127.0.0.1:4242");
  });
});
