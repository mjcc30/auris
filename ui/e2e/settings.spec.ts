import { expect, test } from "@playwright/test";

// #199 + #200 — section Système des Réglages : ligne « Version » (version + tampon
// git + build), ligne « Mise à jour » (vérifier / installer) et ligne « yt-dlp »
// (statut + bouton Télécharger qui installe le binaire dans <data_dir>/bin).

async function openSettings(p: import("@playwright/test").Page) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Réglages" }).click();
  await expect(p.locator(".topbar-title")).toContainText("Réglages");
  // déplier la section Système (repliée par défaut, sauf en recherche)
  await p.locator(".set-group", { hasText: "Système" }).locator(".set-group-head").click();
}

test.describe("Réglages Système : version, mise à jour, yt-dlp (#199/#200)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("les lignes Version et Mise à jour affichent le build courant et l'état à jour", async ({ page }) => {
    await openSettings(page);
    const version = page.locator(".set-row", { hasText: "Version" });
    await expect(version.locator(".set-desc")).toContainText("v0.9.0");
    await expect(version.locator(".set-desc")).toContainText("v0.8.0-12-g970d363");
    await expect(version.locator(".set-desc")).toContainText("2026-11-30 21:00 UTC");
    const update = page.locator(".set-row", { hasText: "Mise à jour" });
    await expect(update.locator(".set-desc")).toContainText("À jour — v0.9.0");
    // #201 : le canal actif est affiché (stable par défaut)
    await expect(update.locator(".set-desc")).toContainText("canal stable");
    // pas de mise à jour dispo dans le mock : pas de bouton « Installer »
    await expect(update.locator("button", { hasText: "Installer" })).toHaveCount(0);
    await expect(update.locator("button", { hasText: "Vérifier" })).toHaveCount(1);
  });

  test("le bouton Télécharger installe yt-dlp et le statut passe à « installé »", async ({ page }) => {
    await openSettings(page);
    const ytdlp = page.locator(".set-row", { hasText: "yt-dlp" });
    // état initial du mock : non trouvé sur le PATH
    await expect(ytdlp.locator(".set-desc")).toContainText("non trouvé");
    await ytdlp.locator("button", { hasText: "Télécharger" }).click();
    // après POST /api/ytdlp/install, le statut rechargé indique la version installée
    await expect(ytdlp.locator(".set-desc")).toContainText("installé — v2026.01.01");
    await expect(ytdlp.locator(".set-desc")).toContainText("géré par Auris");
    await expect(ytdlp.locator(".set-desc")).toContainText("/data/auris/bin/yt-dlp");
  });
});
