import { expect, test } from "@playwright/test";

// #199 + #200 — section Système des Réglages : ligne « Mise à jour » (version +
// tampon git + build + statut de vérification, #418 : la ligne « Version » est
// fusionnée dedans) et ligne « yt-dlp » (statut + bouton Télécharger qui installe
// le binaire dans <data_dir>/bin).

async function openSettings(p: import("@playwright/test").Page) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Réglages" }).click();
  await expect(p.locator(".topbar-title")).toContainText("Réglages");
  // déplier la section Système (repliée par défaut, sauf en recherche)
  // #461 : Système est la première section et dépliée par défaut — ne cliquer que si repliée
  const sys = p.locator(".set-group", { hasText: "Système" });
  await sys.waitFor();
  if (!(await sys.evaluate((el) => el.classList.contains("open")))) await sys.locator(".set-group-head").click();
}

test.describe("Réglages Système : version, mise à jour, yt-dlp (#199/#200)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("la ligne Mise à jour affiche le build courant et l'état à jour (#418 : ligne unique)", async ({ page }) => {
    await openSettings(page);
    // #418 : plus de ligne « Version » séparée
    await expect(page.locator(".set-row .set-label", { hasText: "Version" })).toHaveCount(0);
    const update = page.locator(".set-row", { hasText: "Mise à jour" });
    // version installée + tampon git + build en début de description
    await expect(update.locator(".set-desc")).toContainText("v0.9.0");
    await expect(update.locator(".set-desc")).toContainText("v0.8.0-12-g970d363");
    await expect(update.locator(".set-desc")).toContainText("2026-11-30 21:00 UTC");
    await expect(update.locator(".set-desc")).toContainText("À jour — v0.9.0");
    // #201 : le canal actif est affiché (stable par défaut)
    await expect(update.locator(".set-desc")).toContainText("canal stable");
    // pas de mise à jour dispo dans le mock : pas de bouton « Installer »
    await expect(update.locator("button", { hasText: "Installer" })).toHaveCount(0);
    // #418 : un seul bouton d'action sur la ligne : « Mettre à jour » (principal)
    const maj = update.getByRole("button", { name: "Mettre à jour" });
    await expect(maj).toHaveCount(1);
    await expect(maj).not.toHaveClass(/ghost/);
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

// #461 — « Système » première section des réglages (mise à jour rapide) ;
// la section « À propos » (#441) est supprimée car redondante avec Système.
test.describe("Ordre des sections des Réglages (#461)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("« Système » est la première section, « À propos » n'existe plus, Mise à jour y reste accessible", async ({ page }) => {
    const burger = page.locator(".topbar .nav-toggle");
    if (await burger.isVisible()) await burger.click();
    await page.locator(".nav-item", { hasText: "Réglages" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Réglages");
    const groups = page.locator(".set-group");
    await expect(groups.first()).toContainText("Système");
    await expect(page.locator(".set-group", { hasText: "À propos" })).toHaveCount(0);
    // Système déplié : la ligne « Mise à jour » et les « Journaux » restent là
    await expect(groups.first()).toHaveClass(/open/); // #461 : Système dépliée par défaut
    await expect(page.locator(".set-row", { hasText: "Mise à jour" })).toBeVisible();
    await expect(groups.first().locator(".set-row .set-label", { hasText: "Journaux" })).toBeVisible();
  });
});

test.describe("Cache des flux Archive.org (#578)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("affiche l'usage, désactive le cache et le vide", async ({ page }) => {
    await openSettings(page);
    const playback = page.locator(".set-group", { hasText: "Lecture" });
    if (!(await playback.evaluate((el) => el.classList.contains("open")))) {
      await playback.locator(".set-group-head").click();
    }

    const row = page.locator(".set-row", { hasText: "Cache des flux Archive.org" });
    await expect(row).toBeVisible();
    await expect(row).toContainText("0 o");
    const toggle = row.getByRole("switch", { name: "Cache des flux Archive.org" });
    await expect(toggle).toHaveAttribute("aria-checked", "true");
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-checked", "false");

    page.on("dialog", (dialog) => dialog.accept());
    await row.getByRole("button", { name: "Vider le cache" }).click();
    await expect(page.getByText("Cache nettoyé")).toBeVisible();
  });
});
