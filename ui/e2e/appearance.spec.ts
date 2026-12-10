import { expect, test } from "@playwright/test";

// #435 — Apparence en cartes à aperçu façon Nova : mode Clair/Sombre/Système
// en cartes, packs (aurora/classipod) en cartes avec aperçu coloré depuis le
// CSS du pack, arrière-plan « Pochette (glow) » dynamique.

async function openSettings(p: import("@playwright/test").Page) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Réglages" }).click();
  await expect(p.locator(".topbar-title")).toContainText("Réglages");
}

async function openApparence(p: import("@playwright/test").Page) {
  await openSettings(p);
  const group = p.locator(".set-group", { hasText: "Apparence" });
  await group.locator(".set-group-head").click();
  await expect(group).toHaveClass(/open/);
}

async function resetAppearance(page: import("@playwright/test").Page) {
  // le mock ne reset pas settings : on pose un état connu (anti-fuite entre specs)
  await page.request.put("/api/settings", {
    data: { appearance: { theme: "dark", background: null, accent: "#D4AF37", language: "fr", theme_settings: {}, text_scale: "default", calm_player: true } },
  });
}

async function appearance(page: import("@playwright/test").Page) {
  const s = await page.request.get("/api/settings").then((r) => r.json());
  return s.appearance as { theme: string; background: string | null };
}

test.describe("Apparence en cartes à aperçu (#435)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await resetAppearance(page);
  });

  test("cartes mode (Clair/Sombre/Système) + packs, sélection persistée via API", async ({ page }) => {
    await openApparence(page);

    const themeRow = page.locator(".set-row", { has: page.locator(".set-label", { hasText: /^Thème$/ }) });
    const cards = themeRow.locator(".app-card");
    // 3 modes intégrés + aurora + classipod (mock)
    await expect(cards).toHaveCount(5);
    // la carte active a la bordure accent
    await expect(cards.filter({ hasText: "Sombre" })).toHaveClass(/active/);

    await cards.filter({ hasText: "Clair" }).click();
    await expect(await appearance(page)).toMatchObject({ theme: "light" });
    await expect(cards.filter({ hasText: "Clair" })).toHaveClass(/active/);

    // pack aurora : aperçu coloré depuis le CSS du pack (--bg #0b1020)
    await cards.filter({ hasText: "aurora" }).click();
    await expect(await appearance(page)).toMatchObject({ theme: "aurora" });
    const pvMain = cards.filter({ hasText: "aurora" }).locator(".pv-main");
    expect(await pvMain.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe("rgb(11, 16, 32)");
  });

  test("arrière-plan « Pochette (glow) » : persisté 'cover' + .bg-glow sur la pochette courante", async ({ page }) => {
    await openApparence(page);

    const bgRow = page.locator(".set-row", { has: page.locator(".set-label", { hasText: /^Arrière-plan$/ }) });
    const cards = bgRow.locator(".app-card");
    await expect(cards).toHaveCount(3); // Aucun / Pochette (glow) / Image personnalisée
    await expect(cards.filter({ hasText: "Aucun" })).toHaveClass(/active/);

    await cards.filter({ hasText: "Pochette" }).click();
    await expect(await appearance(page)).toMatchObject({ background: "cover" });

    // glow dynamique rendu derrière l'interface, sur la pochette du morceau courant
    const glow = page.locator(".bg-glow");
    await expect(glow).toBeVisible();
    const img = await glow.evaluate((el) => getComputedStyle(el).backgroundImage);
    expect(img).toContain("/api/library/cover/");

    await cards.filter({ hasText: "Aucun" }).click();
    await expect(await appearance(page)).toMatchObject({ background: null });
    await expect(glow).toHaveCount(0);
  });

  test("mobile 412px : la grille de cartes passe sur au moins 2 colonnes", async ({ page }) => {
    await page.setViewportSize({ width: 412, height: 800 });
    await openApparence(page);
    const themeRow = page.locator(".set-row", { has: page.locator(".set-label", { hasText: /^Thème$/ }) });
    const grid = themeRow.locator(".app-cards");
    const cols = await grid.evaluate((el) => getComputedStyle(el).gridTemplateColumns.split(" ").length);
    expect(cols).toBeGreaterThanOrEqual(2);

    await themeRow.locator(".app-card", { hasText: "Système" }).click();
    await expect(await appearance(page)).toMatchObject({ theme: "system" });
  });
});
