import { expect, test } from "@playwright/test";

// #309 — Réglages → Mise à jour : une vérification en échec affiche un message
// clair (jamais « vundefined »), le canal stable/nightly est sélectionnable,
// et « Redémarrer Auris » n'apparaît qu'après une install réussie.

async function openSettings(p: import("@playwright/test").Page) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Réglages" }).click();
  await expect(p.locator(".topbar-title")).toContainText("Réglages");
  await p.locator(".set-group", { hasText: "Système" }).locator(".set-group-head").click();
}

test.describe("Mise à jour depuis les réglages (#309)", () => {
  test("échec de vérification : message clair, aucun « vundefined »", async ({ page }) => {
    // #309 : on force un check en échec via le hook du mock (déterministe,
    // page.route étant flaky avec ce serveur)
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/set-update", {
      data: {
        update: {
          current_version: "0.9.0",
          latest_version: "",
          update_available: false,
          release_url: null,
          checked_at: 0,
          channel: "stable",
          error: "boom réseau",
        },
      },
    });
    await page.goto("/");
    await openSettings(page);
    const update = page.locator(".set-row", { hasText: "Mise à jour" });
    await expect(update.locator(".set-desc")).toContainText("Vérification impossible");
    await expect(update.locator(".set-desc")).toContainText("boom réseau");
    await expect(page.locator("body")).not.toContainText("vundefined");
    // pas de bouton Installer ni Redémarrer en cas d'échec
    await expect(update.locator("button", { hasText: "Installer" })).toHaveCount(0);
    await expect(update.locator("button", { hasText: "Redémarrer Auris" })).toHaveCount(0);
  });

  test("le sélecteur de canal persiste le choix (stable → nightly)", async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await openSettings(page);
    const update = page.locator(".set-row", { hasText: "Mise à jour" });
    const sel = update.locator("select");
    await expect(sel).toHaveValue("stable");
    await sel.selectOption("nightly");
    await expect(update.locator(".set-desc")).toContainText("canal nightly");
  });
});
