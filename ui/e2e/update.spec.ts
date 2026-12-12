import { expect, test } from "@playwright/test";

// #309 — Réglages → Mise à jour : une vérification en échec affiche un message
// clair (jamais « vundefined »), le canal stable/nightly est sélectionnable,
// et « Redémarrer Auris » n'apparaît qu'après une install réussie.
// #418 — une seule ligne « Mise à jour » (version installée + statut + bouton
// principal « Mettre à jour »), et l'erreur d'install est libellée « Installation
// impossible » (pas « Vérification impossible »).
// #496 — « Avis de mise à jour » façon Readest : auto au démarrage quand une
// version est disponible (1×/version, « Plus tard » persisté), CTA
// « Télécharger et installer », « Journal des modifications » en liste à puces
// avec en-tête « v{latest} (date) ».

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

/** Ignore l'avis auto #496 s'il est ouvert (après un goto avec update_available). */
async function dismissNoticeIfOpen(p: import("@playwright/test").Page) {
  const avis = p.locator(".modal.upd-modal");
  if (await avis.count()) {
    await avis.getByRole("button", { name: "Plus tard" }).click();
    await expect(avis).toHaveCount(0);
  }
}

// Le mock partage son état entre specs : on le remet à zéro après chaque test
// pour ne pas laisser un update_available traîner (#496 : l'avis auto sinon).
test.afterEach(async ({ page }) => {
  await page.request.post("/api/__test/reset").catch(() => {});
});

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

  // #380/#496 : mise à jour disponible -> avis « Avis de mise à jour » (aussi
  // ouvert en auto au démarrage, ignoré ici) -> CTA « Télécharger et
  // installer » -> install -> confirmation « Voulez-vous redémarrer ? »
  // [Plus tard] garde le bouton « Redémarrer Auris » dans la ligne.
  test("mise à jour disponible : avis, CTA installer, install, confirmation de redémarrage", async ({ page }) => {
    await page.addInitScript(() => localStorage.removeItem("auris:updateNotice.dismissed"));
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/set-update", {
      data: { update: { current_version: "0.9.0", latest_version: "nightly-7fef8411", update_available: true, release_url: "https://github.com/mjcc30/auris/releases/tag/nightly", checked_at: 1767000000, channel: "nightly", error: null, notes: "- fix cover url (changelog test)", published_at: "2026-12-12T10:00:00Z" } },
    });
    await page.goto("/");
    // #496 : l'avis s'ouvre automatiquement au démarrage
    await expect(page.locator(".modal.upd-modal")).toBeVisible();
    await dismissNoticeIfOpen(page);
    await openSettings(page);
    const row = page.locator(".set-row", { hasText: "Mise à jour" });
    // badge vert « v… disponible » sur la ligne Système (#380, façon Volumio)
    await expect(page.locator(".set-group", { hasText: "Système" }).locator(".upd-badge")).toHaveText("vnightly-7fef8411 disponible");
    await row.getByRole("button", { name: "Mettre à jour" }).click();
    // #496 : modale « Avis de mise à jour » façon Readest
    const modal = page.locator(".modal-bg .modal.upd-modal");
    await expect(modal).toBeVisible();
    await expect(modal).toContainText("Avis de mise à jour");
    await expect(modal).toContainText("nightly-7fef8411");
    await expect(modal).toContainText("(version installée : v0.9.0)");
    // changelog de la release dans l'avis : en-tête version + date, puce en <li>
    const cl = modal.locator(".upd-changelog");
    await expect(cl).toContainText("Journal des modifications");
    await expect(cl.locator(".upd-changelog-head")).toContainText("vnightly-7fef8411 (");
    await expect(cl.locator("li")).toContainText("fix cover url");
    const cta = modal.getByRole("button", { name: "Télécharger et installer" });
    await expect(cta).toBeVisible();
    // CTA principal (accent), pas un bouton ghost
    await expect(cta).not.toHaveClass(/ghost/);
    await cta.click();
    // install simulée par le mock -> la modale repasse en layout classique et
    // demande le redémarrage
    const modal2 = page.locator(".modal-bg .modal");
    await expect(modal2).toContainText("Voulez-vous redémarrer Auris maintenant ?");
    await modal2.getByRole("button", { name: "Plus tard" }).click();
    await expect(modal2).toHaveCount(0);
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
    await page.addInitScript(() => localStorage.removeItem("auris:updateNotice.dismissed"));
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/set-update", {
      data: { update: { current_version: "0.9.0", latest_version: "nightly-427401f7", update_available: true, release_url: "https://github.com/mjcc30/auris/releases/tag/nightly", checked_at: 1767000000, channel: "nightly", error: null, install_error: "installation du nouveau binaire: helper privilegie en echec: sudo: a password is required" } },
    });
    await page.goto("/");
    await expect(page.locator(".modal.upd-modal")).toBeVisible(); // avis auto #496
    await dismissNoticeIfOpen(page);
    await openSettings(page);
    const row = page.locator(".set-row", { hasText: "Mise à jour" });
    await row.getByRole("button", { name: "Mettre à jour" }).click();
    const modal = page.locator(".modal-bg .modal.upd-modal");
    await expect(modal).toBeVisible();
    await modal.getByRole("button", { name: "Télécharger et installer" }).click();
    // l'échec d'install retombe sur la modale classique avec l'erreur libellée
    const errModal = page.locator(".modal-bg .modal", { hasText: "Mise à jour Auris" });
    await expect(errModal).toContainText("Installation impossible");
    await expect(errModal).toContainText("sudo: a password is required");
    await expect(errModal).not.toContainText("Vérification impossible");
    await expect(errModal.getByRole("button", { name: "Réessayer" })).toBeVisible();
  });

});

test.describe("Avis de mise à jour auto au démarrage (#496)", () => {
  test("avis façon Readest : titre, versions, CTA, journal en liste ; « Plus tard » persiste 1×/version", async ({ page }) => {
    await page.addInitScript(() => localStorage.removeItem("auris:updateNotice.dismissed"));
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/set-update", {
      data: { update: {
        current_version: "0.9.0",
        latest_version: "0.10.0",
        update_available: true,
        release_url: "https://github.com/mjcc30/auris/releases/tag/v0.10.0",
        checked_at: 1767000000,
        channel: "stable",
        error: null,
        notes: "## What's Changed\n* fix cover url by @mjcc30 in https://github.com/mjcc30/auris/pull/1\n* feat: nouveau moteur de recherche\n\n**Full Changelog**: https://github.com/mjcc30/auris/compare/v0.9.0...v0.10.0",
        published_at: "2026-12-12T10:00:00Z",
      } },
    });
    await page.goto("/");
    const avis = page.locator(".modal.upd-modal");
    await expect(avis).toBeVisible();
    await expect(avis).toContainText("Avis de mise à jour");
    await expect(avis).toContainText("Auris v0.10.0 est disponible (version installée : v0.9.0).");
    await expect(avis).toContainText("Télécharger et installer maintenant ?");
    const cta = avis.getByRole("button", { name: "Télécharger et installer" });
    await expect(cta).toBeVisible();
    await expect(cta).not.toHaveClass(/ghost/);
    // journal des modifications : en-tête « v0.10.0 (date) », puces rendues en <li>,
    // liens markdown et « Full Changelog » nettoyés
    const cl = avis.locator(".upd-changelog");
    await expect(cl).toContainText("Journal des modifications");
    await expect(cl.locator(".upd-changelog-head")).toContainText("v0.10.0 (");
    await expect(cl.locator("li").first()).toContainText("fix cover url");
    await expect(cl.locator("li")).toHaveCount(2);
    await expect(cl).not.toContainText("Full Changelog");
    await expect(cl).not.toContainText("https://");
    // « Plus tard » ferme l'avis et le persiste pour cette version
    await avis.getByRole("button", { name: "Plus tard" }).click();
    await expect(avis).toHaveCount(0);
    await page.reload();
    await expect(page.locator(".modal.upd-modal")).toHaveCount(0);
  });

  test("une version suivante réaffiche l'avis même si la précédente était ignorée", async ({ page }) => {
    await page.addInitScript(() => localStorage.removeItem("auris:updateNotice.dismissed"));
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/set-update", {
      data: { update: { current_version: "0.9.0", latest_version: "0.10.0", update_available: true, release_url: null, checked_at: 1767000000, channel: "stable", error: null } },
    });
    await page.goto("/");
    const avis = page.locator(".modal.upd-modal");
    await expect(avis).toBeVisible();
    await avis.getByRole("button", { name: "Plus tard" }).click();
    await expect(avis).toHaveCount(0);
    // v0.10.1 publiée -> l'avis réapparaît au rechargement
    await page.request.post("/api/__test/set-update", {
      data: { update: { current_version: "0.9.0", latest_version: "0.10.1", update_available: true, release_url: null, checked_at: 1767000100, channel: "stable", error: null } },
    });
    await page.reload();
    await expect(page.locator(".modal.upd-modal")).toBeVisible();
    await expect(page.locator(".modal.upd-modal")).toContainText("v0.10.1");
  });

  test("pas d'avis quand à jour ou quand la vérification échoue", async ({ page }) => {
    await page.addInitScript(() => localStorage.removeItem("auris:updateNotice.dismissed"));
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/set-update", {
      data: { update: { current_version: "0.9.0", latest_version: "0.9.0", update_available: false, release_url: null, checked_at: 1767000000, channel: "stable", error: null } },
    });
    await page.goto("/");
    await expect(page.locator(".modal.upd-modal")).toHaveCount(0);
    await page.request.post("/api/__test/set-update", {
      data: { update: { current_version: "0.9.0", latest_version: "", update_available: false, release_url: null, checked_at: 0, channel: "stable", error: "boom réseau" } },
    });
    await page.reload();
    await expect(page.locator(".modal.upd-modal")).toHaveCount(0);
  });
});
