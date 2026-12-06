import { expect, test } from "@playwright/test";

// #155 — Réglages : section « Modules » (toggles persistés via
// PUT /api/settings/modules) et section « Catalogue de thèmes » (registre mock,
// aperçu, install + activation en un clic, réglages du pack actif).

async function openSettings(p: import("@playwright/test").Page) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Réglages" }).click();
  await expect(p.locator(".topbar-title")).toContainText("Réglages");
}

async function openSection(p: import("@playwright/test").Page, title: string) {
  const group = p.locator(".set-group", { hasText: title });
  await group.locator(".set-group-head").click();
  await expect(group).toHaveClass(/open/);
}

test.describe("Réglages : modules core + catalogue de thèmes (#155)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("section Modules : toggles persistés via PUT /api/settings/modules", async ({ page }) => {
    await openSettings(page);
    await openSection(page, "Modules");

    const flow = page.locator(".set-row", { has: page.locator(".set-label", { hasText: /^Flow$/ }) });
    await expect(flow.locator(".switch")).toHaveClass(/on/);
    await flow.locator(".switch").click();
    await expect(flow.locator(".switch")).not.toHaveClass(/on/);

    // persisté côté serveur (GET /api/settings reflète le toggle)
    const mods = await page.request.get("/api/settings").then((r) => r.json());
    expect(mods.modules.flow).toBe(false);
    expect(mods.modules.automix).toBe(true);

    const sing = page.locator(".set-row", { has: page.locator(".set-label", { hasText: /^Sing$/ }) });
    await sing.locator(".switch").click();
    const mods2 = await page.request.get("/api/settings").then((r) => r.json());
    expect(mods2.modules.sing).toBe(false);
    expect(mods2.modules.flow).toBe(false);
  });

  test("catalogue de thèmes : liste du registre, recherche, aperçu", async ({ page }) => {
    await openSettings(page);
    await openSection(page, "Catalogue de thèmes");

    await expect(page.locator(".src-card", { hasText: "Classipod Dark" })).toHaveCount(1);
    await expect(page.locator(".src-card", { hasText: "Aurora 2" })).toHaveCount(1);
    // aperçu (img) pour l'entrée qui a un preview_url
    await expect(page.locator(".src-card", { hasText: "Classipod Dark" }).locator("img")).toHaveCount(1);
    // URL du registre pré-remplie
    await expect(page.locator(".set-row", { hasText: "Registre de thèmes" }).locator("input"))
      .toHaveValue("https://raw.githubusercontent.com/mjcc30/auris-themes/main/index.json");

    // recherche
    await page.locator(`input[placeholder="Rechercher dans le catalogue…"]`).fill("aurora");
    await expect(page.locator(".src-card", { hasText: "Aurora 2" })).toHaveCount(1);
    await expect(page.locator(".src-card", { hasText: "Classipod Dark" })).toHaveCount(0);
  });

  test("installer un thème en un clic : installé + activé + réglages du pack", async ({ page }) => {
    await openSettings(page);
    await openSection(page, "Catalogue de thèmes");

    const card = page.locator(".src-card", { hasText: "Classipod Dark" });
    await card.locator("button", { hasText: "Installer" }).click();
    // install + activation en un clic : badge « actif » direct
    await expect(card.locator(".badge.ok", { hasText: "actif" })).toHaveCount(1);

    // le thème est activé côté serveur (persisté)
    const settings = await page.request.get("/api/settings").then((r) => r.json());
    expect(settings.appearance.theme).toBe("classipod-dark");

    // le pack apparaît dans GET /api/packs avec aperçu + schéma
    const packs = await page.request.get("/api/packs").then((r) => r.json());
    const demo = packs.themes.find((t) => t.id === "classipod-dark");
    expect(demo.preview).toBe(true);
    expect(demo.has_settings).toBe(true);

    // le schéma du pack actif s'affiche dans la section Apparence
    await openSection(page, "Apparence");
    const tsRow = page.locator(".set-row", { hasText: "Réglages du thème" });
    await expect(tsRow).toHaveCount(1);
    await expect(tsRow).toContainText("Accent");
    // double install -> 409
    const resp = await page.request.post("/api/themes/classipod-dark/install-from-catalog");
    expect(resp.status()).toBe(409);
  });
});
