import { expect, test } from "@playwright/test";

// #441 — section « À propos » dans Réglages (façon Nova) : version du binaire
// + tampon git, version de l'UI embarquée, accès à l'updater (modale existante)
// et aux journaux (modale existante). aussi testée en recherche et à 412px.

async function openSettings(p: import("@playwright/test").Page) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Réglages" }).click();
  await expect(p.locator(".topbar-title")).toContainText("Réglages");
}

async function openAbout(p: import("@playwright/test").Page) {
  await openSettings(p);
  await p.locator(".set-group", { hasText: "À propos" }).locator(".set-group-head").click();
  return p.locator(".set-group", { hasText: "À propos" });
}

test.describe("Section À propos des Réglages #441", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("versions binaire + UI, puis liens updater et journaux", async ({ page }) => {
    const about = await openAbout(page);

    // version du binaire : version + tampon git + build + os/arch (mock)
    const vRow = about.locator(".set-row", { hasText: "Version d'Auris" });
    await expect(vRow.locator(".set-desc")).toContainText("v0.9.0");
    await expect(vRow.locator(".set-desc")).toContainText("v0.8.0-12-g970d363");
    await expect(vRow.locator(".set-desc")).toContainText("2026-11-30 21:00 UTC");
    await expect(vRow.locator(".set-desc")).toContainText("linux/x86_64");

    // version de l'interface web embarquée (ui/package.json)
    const uiRow = about.locator(".set-row", { hasText: "Version de l'interface" });
    await expect(uiRow.locator(".set-desc")).toContainText("v0.1.0");

    // lien updater : ouvre la modale « Mise à jour Auris » existante
    const updRow = about.locator(".set-row", { hasText: "Mise à jour" });
    await expect(updRow.locator(".set-desc")).toContainText("À jour — v0.9.0");
    await updRow.getByRole("button", { name: "Mettre à jour" }).click();
    const modal = page.locator(".modal-bg .modal");
    await expect(modal).toBeVisible();
    await expect(modal.locator("h2")).toHaveText("Mise à jour Auris");
    await expect(modal).toContainText("Déjà à jour — v0.9.0");
    await modal.locator(".modal-head .icon-btn").click();
    await expect(modal).toHaveCount(0);

    // lien journaux : ouvre la modale logs existante avec le contenu du mock
    const logsRow = about.locator(".set-row", { hasText: "Journaux" });
    await logsRow.getByRole("button", { name: "Voir les logs" }).click();
    const logsModal = page.locator(".modal-bg .modal.wide");
    await expect(logsModal).toBeVisible();
    await expect(logsModal.locator("pre.logs")).toContainText("[mock] auris démarré");
    await logsModal.locator(".modal-head .icon-btn").click();
    await expect(logsModal).toHaveCount(0);
  });

  test("la recherche « version » déplie la section À propos sans clic", async ({ page }) => {
    await openSettings(page);
    const about = page.locator(".set-group", { hasText: "À propos" });
    await expect(about.locator(".set-row")).toHaveCount(0);
    await page.locator('input[placeholder="Rechercher dans les réglages…"]').fill("version");
    // en recherche la section est dépliée : les lignes « version » sont visibles sans clic
    await expect(about.locator(".set-row", { hasText: "Version d'Auris" }).locator(".set-desc")).toContainText("v0.9.0");
    await expect(about.locator(".set-row", { hasText: "Version de l'interface" }).locator(".set-desc")).toContainText("v0.1.0");
  });

  test("mobile 412px : la section À propos reste lisible", async ({ page }) => {
    await page.setViewportSize({ width: 412, height: 915 });
    const about = await openAbout(page);
    await expect(about.locator(".set-row", { hasText: "Version d'Auris" }).locator(".set-desc")).toBeVisible();
    await expect(about.locator(".set-row", { hasText: "Journaux" }).locator("button", { hasText: "Voir les logs" })).toBeVisible();
    // pas de débordement horizontal
    const m = await page.evaluate(() => ({ vw: window.innerWidth, sw: document.documentElement.scrollWidth }));
    expect(m.sw).toBeLessThanOrEqual(m.vw + 1);
  });
});
