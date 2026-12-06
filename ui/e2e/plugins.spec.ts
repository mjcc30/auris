import { expect, test } from "@playwright/test";

// #154 — vue Plugins : onglet « Catalogue » (recherche, filtres, install en un
// clic depuis le registre mock) + onglet « Installés ».

async function openPlugins(p: import("@playwright/test").Page) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Plugins" }).click();
  await expect(p.locator(".topbar-title")).toContainText("Plugins");
}

test.describe("Plugins : catalogue communautaire (#154)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("l'onglet Installés est vide par défaut, le Catalogue liste le registre", async ({ page }) => {
    await openPlugins(page);
    await expect(page.locator(".plugins-view")).toContainText("Aucun plugin installé.");

    await page.locator(".seg-btn", { hasText: "Catalogue" }).click();
    const cards = page.locator(".mr-peer");
    await expect(cards).toHaveCount(3);
    await expect(page.locator(".plugins-view")).toContainText("Qobuz");
    await expect(page.locator(".plugins-view")).toContainText("Paroles sync");
    await expect(page.locator(".plugins-view")).toContainText("Chromecast");
    // URL du registre configurable, pré-remplie
    await expect(page.locator(`input[title="URL du registre"]`)).toHaveValue(
      "https://raw.githubusercontent.com/mjcc30/auris-plugins/main/index.json",
    );
  });

  test("recherche + filtre par catégorie dans le catalogue", async ({ page }) => {
    await openPlugins(page);
    await page.locator(".seg-btn", { hasText: "Catalogue" }).click();
    await expect(page.locator(".mr-peer")).toHaveCount(3);

    await page.locator(`input[placeholder="Rechercher dans le catalogue…"]`).fill("qobuz");
    await expect(page.locator(".mr-peer")).toHaveCount(1);
    await expect(page.locator(".mr-peer").first()).toContainText("Qobuz");

    await page.locator(`input[placeholder="Rechercher dans le catalogue…"]`).fill("");
    await page.locator(".seg-btn", { hasText: "Source" }).click();
    await expect(page.locator(".mr-peer")).toHaveCount(1);
    await expect(page.locator(".mr-peer").first()).toContainText("Qobuz");

    await page.locator(".seg-btn", { hasText: "Métadonnées" }).click();
    await expect(page.locator(".mr-peer")).toHaveCount(1);
    await expect(page.locator(".mr-peer").first()).toContainText("Paroles sync");
  });

  test("installer en un clic depuis le catalogue, puis vu dans Installés activé", async ({ page }) => {
    await openPlugins(page);
    await page.locator(".seg-btn", { hasText: "Catalogue" }).click();

    const card = page.locator(".mr-peer", { hasText: "Qobuz" });
    await card.locator("button", { hasText: "Installer" }).click();
    // l'entrée passe « Installé » dans le catalogue
    await expect(card.locator(".badge.ok").first()).toContainText("Installé");

    // et apparaît dans l'onglet Installés, activé
    await page.locator(".seg-btn", { hasText: "Installés" }).click();
    const installed = page.locator(".mr-peer", { hasText: "Qobuz" });
    await expect(installed).toHaveCount(1);
    await expect(installed.locator(".mr-name")).toContainText("0.2.1");
    await expect(installed.locator(".switch.on")).toHaveCount(1);
  });
});
