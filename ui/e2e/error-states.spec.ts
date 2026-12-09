import { expect, test } from "@playwright/test";

// #369 — les vues qui chargent une API au montage (Multiroom, Plugins) ne doivent
// pas rester bloquées sur « Chargement… » si l'API échoue : état d'erreur + bouton
// « Réessayer » qui récupère quand l'API revient.

async function openView(p: import("@playwright/test").Page, label: string, title: string) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: label }).click();
  await expect(p.locator(".topbar-title")).toContainText(title);
}

test.describe("états d'erreur des vues (#369)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
  });

  test("Multiroom : erreur affichée si /api/multiroom/state échoue, « Réessayer » récupère", async ({ page }) => {

    let fail = true;
    await page.context().route("**/api/multiroom/state", (r) =>
      fail ? r.abort() : r.fulfill({ json: { self_id: "mock-self", self_name: "Auris Mock", peers: [], groups: [], clocks: [] } }));

    await test.step("Given l'API multiroom en panne, j'ouvre la vue Multiroom", async () => {
      await page.goto("/");
      await openView(page, "Multiroom", "Multiroom");
    });

    await test.step("Then un état d'erreur s'affiche (pas « Chargement… » éternel) avec un bouton Réessayer", async () => {
      await expect(page.getByText("Impossible de charger")).toBeVisible();
      await expect(page.locator("button", { hasText: "Réessayer" })).toBeVisible();
    });

    await test.step("When l'API revient et je clique sur Réessayer", async () => {
      fail = false;
      await page.locator("button", { hasText: "Réessayer" }).click();
    });

    await test.step("Then la vue affiche son contenu normal", async () => {
      await expect(page.getByText("Aucun autre Auris détecté")).toBeVisible();
    });
  });

  test("Plugins : erreur affichée si /api/plugins échoue, « Réessayer » récupère", async ({ page }) => {

    let fail = true;
    await page.context().route("**/api/plugins", (r) => (fail ? r.abort() : r.fulfill({ json: [] })));

    await test.step("Given l'API plugins en panne, j'ouvre la vue Plugins", async () => {
      await page.goto("/");
      await openView(page, "Plugins", "Plugins");
    });

    await test.step("Then un état d'erreur s'affiche avec un bouton Réessayer", async () => {
      await expect(page.getByText("Impossible de charger")).toBeVisible();
      await expect(page.locator("button", { hasText: "Réessayer" })).toBeVisible();
    });

    await test.step("When l'API revient et je clique sur Réessayer", async () => {
      fail = false;
      await page.locator("button", { hasText: "Réessayer" }).click();
    });

    await test.step("Then la vue affiche la liste vide normale", async () => {
      await expect(page.getByText("Aucun plugin installé")).toBeVisible();
    });
  });
});
