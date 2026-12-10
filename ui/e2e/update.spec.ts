import { expect, test } from "@playwright/test";

// #309 — Réglages → Mise à jour : une vérification en échec affiche un message
// clair (jamais « vundefined »), le canal stable/nightly est sélectionnable,
// et « Redémarrer Auris » n'apparaît qu'après une install réussie.
// #418 — une seule ligne « Mise à jour » (version installée + statut + bouton
// principal « Mettre à jour »), et l'erreur d'install est libellée « Installation
// impossible » (pas « Vérification impossible »).

async function openSettings(p: import("@playwright/test").Page) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Réglages" }).click();
  await expect(p.locator(".topbar-title")).toContainText("Réglages");
  // #461 : Système est la première section et dépliée par défaut — ne cliquer que si repliée
  const sys = p.locator(".set-group", { hasText: "Système" });
  await sys.waitFor();
  if (!(await sys.evaluate((el) => el.classList.contains("open")))) await sys.locator(".set-group-head").click();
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
    // #418 : une seule ligne « Mise à jour » — la ligne « Version » est supprimée
    await expect(page.locator(".set-row .set-label", { hasText: "Version" })).toHaveCount(0);
    await expect(update.locator(".set-desc")).toContainText("v0.9.0");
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

  // #380 : la modale récapitule le résultat même quand on est déjà à jour.
  test("modale « à jour » : versions, canal et date de vérification", async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/set-update", {
      data: { update: { current_version: "0.9.0", latest_version: "0.9.0", update_available: false, release_url: null, checked_at: 1767000000, channel: "stable", error: null } },
    });
    await page.goto("/");
    await openSettings(page);
    const row = page.locator(".set-row", { hasText: "Mise à jour" });
    await row.getByRole("button", { name: "Mettre à jour" }).click();
    const modal = page.locator(".modal-bg .modal", { hasText: "Mise à jour Auris" });
    await expect(modal).toBeVisible();
    await expect(modal).toContainText("Déjà à jour");
    await expect(modal).toContainText("v0.9.0");
    await expect(modal).toContainText("canal stable");
    // pas de bouton « Mettre à jour » quand on est à jour
    await expect(modal.getByRole("button", { name: "Mettre à jour" })).toHaveCount(0);
    await modal.locator(".btn.ghost", { hasText: "Fermer" }).click();
    await expect(modal).toHaveCount(0);
  });

  // #380 : mise à jour disponible -> modale + bouton vert « Mettre à jour » ->
  // install -> confirmation « Voulez-vous redémarrer ? » [Plus tard] garde le
  // bouton « Redémarrer Auris » dans la ligne.
  test("mise à jour disponible : modale, bouton vert, install, confirmation de redémarrage", async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/set-update", {
      data: { update: { current_version: "0.9.0", latest_version: "nightly-7fef8411", update_available: true, release_url: "https://github.com/mjcc30/auris/releases/tag/nightly", checked_at: 1767000000, channel: "nightly", error: null, notes: "- fix cover url (changelog test)" } },
    });
    await page.goto("/");
    await openSettings(page);
    const row = page.locator(".set-row", { hasText: "Mise à jour" });
    await row.getByRole("button", { name: "Mettre à jour" }).click();
    const modal = page.locator(".modal-bg .modal", { hasText: "Mise à jour Auris" });
    await expect(modal).toContainText("Mise à jour disponible");
    await expect(modal).toContainText("nightly-7fef8411");
    // badge vert « v… disponible » sur la ligne Système (#380, façon Volumio)
    await expect(page.locator(".set-group", { hasText: "Système" }).locator(".upd-badge")).toHaveText("vnightly-7fef8411 disponible");
    // changelog de la release dans la modale
    await expect(modal.locator(".upd-notes")).toContainText("Notes de version");
    await expect(modal.locator(".upd-notes")).toContainText("fix cover url");
    const maj = modal.getByRole("button", { name: "Mettre à jour" });
    await expect(maj).toBeVisible();
    // bouton principal (accent/vert), pas un bouton ghost
    await expect(maj).not.toHaveClass(/ghost/);
    await maj.click();
    // install simulée par le mock -> modale demande le redémarrage
    await expect(modal).toContainText("Voulez-vous redémarrer Auris maintenant ?");
    await modal.getByRole("button", { name: "Plus tard" }).click();
    await expect(modal).toHaveCount(0);
    // « Plus tard » garde « Redémarrer Auris » dans la ligne
    const restart = row.getByRole("button", { name: "Redémarrer Auris" });
    await expect(restart).toBeVisible();
    await restart.click();
    await expect(page.locator(".toast")).toContainText("redémarré");
  });

  // #418 : une seule ligne « Mise à jour » affiche la version installée (sha git
  // compris) et son bouton principal « Mettre à jour » ouvre la modale.
  test("ligne unique « Mise à jour » : version installée + bouton « Mettre à jour »", async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/set-update", {
      data: { update: { current_version: "0.9.0", latest_version: "0.9.0", update_available: false, release_url: null, checked_at: 1767000000, channel: "stable", error: null } },
    });
    await page.goto("/");
    await openSettings(page);
    await expect(page.locator(".set-row .set-label", { hasText: "Version" })).toHaveCount(0);
    const row = page.locator(".set-row", { hasText: "Mise à jour" });
    await expect(row.locator(".set-desc")).toContainText("v0.9.0");
    await expect(row.locator(".set-desc")).toContainText("g970d363");
    await row.getByRole("button", { name: "Mettre à jour" }).click();
    const modal = page.locator(".modal-bg .modal", { hasText: "Mise à jour Auris" });
    await expect(modal).toBeVisible();
    await expect(modal).toContainText("Déjà à jour");
  });

  // #380 : erreur de check -> modale avec message clair + « Réessayer ».
  test("erreur de vérification : modale avec « Réessayer »", async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/set-update", {
      data: { update: { current_version: "0.9.0", latest_version: "", update_available: false, release_url: null, checked_at: 0, channel: "stable", error: "boom réseau" } },
    });
    await page.goto("/");
    await openSettings(page);
    const row = page.locator(".set-row", { hasText: "Mise à jour" });
    await row.getByRole("button", { name: "Mettre à jour" }).click();
    const modal = page.locator(".modal-bg .modal", { hasText: "Mise à jour Auris" });
    await expect(modal).toContainText("Vérification impossible");
    await expect(modal).toContainText("boom réseau");
    await expect(modal.getByRole("button", { name: "Réessayer" })).toBeVisible();
  });

  // #418 : une install qui échoue (ex. sudo -n « a password is required » sur
  // install système) est libellée « Installation impossible » — pas « Vérification
  // impossible » — et « Réessayer » est présent.
  test("erreur d'installation : « Installation impossible » + Réessayer", async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/set-update", {
      data: { update: { current_version: "0.9.0", latest_version: "nightly-427401f7", update_available: true, release_url: "https://github.com/mjcc30/auris/releases/tag/nightly", checked_at: 1767000000, channel: "nightly", error: null, install_error: "installation du nouveau binaire: helper privilegie en echec: sudo: a password is required" } },
    });
    await page.goto("/");
    await openSettings(page);
    const row = page.locator(".set-row", { hasText: "Mise à jour" });
    await row.getByRole("button", { name: "Mettre à jour" }).click();
    const modal = page.locator(".modal-bg .modal", { hasText: "Mise à jour Auris" });
    await expect(modal).toContainText("Mise à jour disponible");
    await modal.getByRole("button", { name: "Mettre à jour" }).click();
    await expect(modal).toContainText("Installation impossible");
    await expect(modal).toContainText("sudo: a password is required");
    await expect(modal).not.toContainText("Vérification impossible");
    await expect(modal.getByRole("button", { name: "Réessayer" })).toBeVisible();
  });

});
