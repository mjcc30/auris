import { expect, test } from "@playwright/test";

// Scénarios BDD sur la navigation entre vues et la bibliothèque.

test.describe("navigation et bibliothèque", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
  });

  test("la vue Bibliothèque liste les titres et un clic lance la lecture depuis ce titre", async ({ page }) => {
    await test.step("Given la page d'accueil", async () => {
      await expect(page.locator(".topbar-title")).toContainText("Accueil");
    });

    await test.step("When j'ouvre la Bibliothèque", async () => {
      await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
      await expect(page.locator(".topbar-title")).toContainText("Bibliothèque");
    });

    await test.step("Then les 3 titres du mock sont listés", async () => {
      await expect(page.locator(".content table.tracks tbody tr")).toHaveCount(3);
    });

    await test.step("When je clique sur la 2e ligne", async () => {
      await page.locator(".content table.tracks tbody tr").nth(1).click();
    });

    await test.step("Then le lecteur affiche le 2e titre", async () => {
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Deux");
    });
  });

  test("détail d'un album : état d'erreur + « Réessayer » si l'API échoue (#370)", async ({ page }) => {

    const albumPayload = {
      album: { id: "al1", title: "Album Alpha", artist: "Artiste Test", year: 2020, cover_track_id: "t1", track_count: 2, duration_secs: 400 },
      tracks: [
        { id: "t1", title: "Morceau Un", artist: "Artiste Test", album: "Album Alpha", duration_secs: 201, uri: "auris://local/t1", source_id: "local", format: null, has_cover: false },
        { id: "t2", title: "Morceau Deux", artist: "Artiste Test", album: "Album Alpha", duration_secs: 202, uri: "auris://local/t2", source_id: "local", format: null, has_cover: false },
      ],
      cover_url: null,
    };
    let fail = true;
    // context.route : le SW du PWA contourne page.route
    await page.context().route("**/api/library/albums/*", (r) => (fail ? r.abort() : r.fulfill({ json: albumPayload })));

    await test.step("Given l'API album en panne, j'ouvre un album depuis la Bibliothèque", async () => {
      await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
      await page.locator(".seg-btn", { hasText: "Albums" }).click();
      await page.locator(".card").first().click();
      await expect(page.locator("h1")).toContainText("Album Alpha");
    });

    await test.step("Then un état d'erreur s'affiche (pas « Aucun titre. » trompeur)", async () => {
      await expect(page.getByText("Impossible de charger l'album")).toBeVisible();
      await expect(page.locator("button", { hasText: "Réessayer" })).toBeVisible();
    });

    await test.step("When l'API revient et je clique sur Réessayer", async () => {
      fail = false;
      await page.locator("button", { hasText: "Réessayer" }).click();
    });

    await test.step("Then les titres de l'album sont listés", async () => {
      await expect(page.locator("table.tracks tbody tr")).toHaveCount(2);
    });
  });
});
