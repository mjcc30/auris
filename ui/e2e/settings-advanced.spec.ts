import { expect, test } from "@playwright/test";

// #215 — divulgation progressive (principes Rozycka) : les réglages experts de
// la carte Lecture (rééchantillonnage, mode DSD/DoP) sont cachés par défaut
// derrière « Réglages avancés » et accessibles en ≤ 2 clics. En recherche, le
// dépliable est ouvert automatiquement.

async function openSettings(p: import("@playwright/test").Page) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Réglages" }).click();
  await expect(p.locator(".topbar-title")).toContainText("Réglages");
}

test.describe("Divulgation progressive des réglages (#215)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("les réglages experts sont cachés, puis visibles en 1 clic sur « Avancé »", async ({ page }) => {
    await openSettings(page);
    // #461 : Système est la première section (dépliée par défaut) ; on cible Lecture par son titre
    const lecture = page.locator(".set-group").filter({ has: page.locator(".set-group-title", { hasText: /^Lecture$/ }) });
    await lecture.locator(".set-group-head").click(); // #461 : déplier Lecture (Système est ouverte par défaut)
    await expect(lecture.locator(".set-group-title")).toContainText("Lecture");
    const resampling = lecture.locator(".set-row", { hasText: "Rééchantillonnage" });
    const dsd = lecture.locator(".set-row", { hasText: "Lecture DSD" });
    // cachés par défaut, badge « expert » visible sur le dépliable
    await expect(resampling).toHaveCount(0);
    await expect(dsd).toHaveCount(0);
    const advHead = lecture.locator(".adv-head");
    await expect(advHead).toHaveCount(1);
    await expect(advHead.locator(".badge.expert")).toHaveText("expert");
    // 1 clic suffit (≤ 2 requis par l'issue)
    await advHead.click();
    await expect(resampling).toHaveCount(1);
    await expect(dsd).toHaveCount(1);
    // les réglages simples restent visibles sans clic
    await expect(lecture.locator(".set-row", { hasText: "crossfade" })).toHaveCount(1);
  });

  test("la recherche « rééchantillonnage » ouvre le dépliable sans clic", async ({ page }) => {
    await openSettings(page);
    const lecture = page.locator(".set-group").filter({ has: page.locator(".set-group-title", { hasText: /^Lecture$/ }) });
    await expect(lecture.locator(".set-row", { hasText: "Rééchantillonnage" })).toHaveCount(0);
    await page.locator('input[placeholder="Rechercher dans les réglages…"]').fill("rééchantillonnage");
    await expect(lecture.locator(".set-row", { hasText: "Rééchantillonnage" })).toHaveCount(1);
  });
});
