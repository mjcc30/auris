import { expect, test } from "@playwright/test";

// #463 — le scan vit dans la vue Sources, par source, et seulement pour les
// sources fichiers (local/usb/smb/upnp). La progression #319 a été déplacée avec.

const NAS = { id: "mock-nas", name: "NAS — FLAC", enabled: true, kind: "smb", host: "192.0.2.129", share: "musique" };
const RADIO = { id: "mock-radio", name: "FIP", enabled: true, kind: "radio", url: "http://192.0.2.10:8000/fip.mp3" };

test.describe("Scan par source dans Sources (#463, progression #319)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: [NAS, RADIO], health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
  });

  test("bouton « Scanner cette source » sur une source SMB, absent sur une radio", async ({ page }) => {
    const nasRow = page.locator(".src-card", { hasText: "NAS — FLAC" });
    await expect(nasRow.getByTitle("Scanner cette source")).toBeVisible();
    const radioRow = page.locator(".src-card", { hasText: "FIP" });
    await expect(radioRow.getByTitle("Scanner cette source")).toHaveCount(0);
  });

  test("cliquer sur Scanner affiche la progression dans Sources puis le résumé final", async ({ page }) => {
    const btn = page.locator(".src-card", { hasText: "NAS — FLAC" }).getByTitle("Scanner cette source");
    await btn.click();

    // la barre de progression apparaît avec la phase et les compteurs
    const bar = page.locator(".scan-progress");
    await expect(bar).toBeVisible();
    await expect(bar.locator(".scan-progress-label")).toContainText(/Sonde \d+ \/ 5|Découverte/);
    await expect(bar.locator(".scan-progress-track .fill")).toBeVisible();

    // le mock termine le scan après quelques polls : la barre disparaît
    await expect(bar).toBeHidden({ timeout: 15000 });
    await expect(page.locator(".toast")).toContainText("Scan terminé");
  });

  test("le bouton reste désactivé pendant que le scan tourne", async ({ page }) => {
    const btn = page.locator(".src-card", { hasText: "NAS — FLAC" }).getByTitle("Scanner cette source");
    await btn.click();
    await expect(page.locator(".scan-progress")).toBeVisible();
    await expect(btn).toBeDisabled();
    await expect(page.locator(".scan-progress")).toBeHidden({ timeout: 15000 });
  });

  test("Bibliothèque n'a plus de bouton de scan global", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Bibliothèque");
    await expect(page.getByRole("button", { name: /Scanner la source|Scan…/ })).toHaveCount(0);
  });
});

test.describe("Parcourir — « Mettre à jour le dossier » réservé aux sources fichiers (#463)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: [NAS, RADIO], health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await expect(page.locator(".content h1")).toContainText("Toutes les sources");
  });

  test("présent dans une source SMB, absent dans une webradio", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "NAS — FLAC" }).click();
    await expect(page.locator(".content h1")).toContainText("NAS — FLAC");
    await page.locator(".content .grid .card", { hasText: "flac" }).locator(".card-menu").click();
    await expect(page.locator(".ctx-menu")).toBeVisible();
    await expect(page.locator(".ctx-item", { hasText: "Mettre à jour le dossier" })).toHaveCount(1);
    await page.locator(".ctx-item", { hasText: "Mettre à jour le dossier" }).click();
    await expect(page.locator(".ctx-menu")).toBeHidden();

    // #475 : crumb racine = icône home seule, adressé par aria-label
    await page.locator('.crumb .crumb-btn[aria-label="Toutes les sources"]').click();
    await page.locator(".content .grid .card", { hasText: "FIP" }).click();
    await expect(page.locator(".content h1")).toContainText("FIP");
    await page.locator(".content .grid .card", { hasText: "Flux FIP" }).locator(".card-menu").click();
    await expect(page.locator(".ctx-menu")).toBeVisible();
    await expect(page.locator(".ctx-item", { hasText: "Mettre à jour le dossier" })).toHaveCount(0);
  });
});
