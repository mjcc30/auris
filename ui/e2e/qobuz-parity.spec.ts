import { expect, test } from "@playwright/test";

// #510 — parité play.qobuz.com dans Parcourir : arborescence Qobuz
// (Découvrir / Magazine / Favoris / Mes playlists), pochettes distantes
// via /api/browse/cover, et playlists affichées en liste avec durée.

const SOURCES = [{ id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" }];

test.describe("Qobuz — parité play.qobuz.com (#510)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.locator(".content .grid .card", { hasText: "Qobuz" }).click();
    await expect(page.locator(".content h1")).toContainText("Qobuz");
  });

  test("la racine Qobuz = Découvrir, Magazine, Favoris, Mes playlists", async ({ page }) => {
    const cards = page.locator(".content .grid .card");
    await expect(cards).toHaveCount(4);
    await expect(cards.nth(0)).toContainText("Découvrir");
    await expect(cards.nth(1)).toContainText("Magazine");
    await expect(cards.nth(2)).toContainText("Favoris");
    await expect(cards.nth(3)).toContainText("Mes playlists");
  });

  test("Découvrir -> Nouveautés : cards album nommées « Titre — Artiste » avec pochette", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Découvrir" }).click();
    const sections = page.locator(".content .grid .card");
    await expect(sections.filter({ hasText: "Sorties suivies" })).toHaveCount(1);
    await expect(sections.filter({ hasText: "Playlists Qobuz" })).toHaveCount(1);
    await sections.filter({ hasText: "Nouveautés" }).click();
    const albums = page.locator(".content .grid .card");
    await expect(albums).toHaveCount(2);
    await expect(albums.nth(0)).toContainText("Dune (Live) — Hans Zimmer");
    // #510 : pochette distante affichée sur la card (img, pas l'icône note)
    await expect(albums.nth(0).locator(".cover img")).toHaveCount(1);
    await expect(albums.nth(1).locator(".cover img")).toHaveCount(1);
  });

  test("Découvrir -> Tags -> Best of : playlists éditoriales par tag", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Découvrir" }).click();
    await page.locator(".content .grid .card", { hasText: "Tags" }).click();
    await page.locator(".content .grid .card", { hasText: "Best of" }).click();
    const pl = page.locator(".content .grid .card", { hasText: "Best of 2026 — Qobuz" });
    await expect(pl).toHaveCount(1);
    await expect(pl.locator(".cover img")).toHaveCount(1);
  });

  test("Mes playlists -> playlist : pistes en liste auto avec pochette, artiste et durée", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Mes playlists" }).click();
    const pl = page.locator(".content .grid .card", { hasText: "An Introduction to Qobuz" });
    await expect(pl.locator(".cover img")).toHaveCount(1);
    await pl.click();

    // #510 : dossier 100 % audio -> vue liste automatique (comme play.qobuz.com)
    const rows = page.locator(".content .browse-row");
    await expect(rows).toHaveCount(3);
    await expect(rows.nth(0)).toContainText("1. Melanie De Biasio — Your Freedom Is the End of Me (03:50)");
    await expect(rows.nth(2)).toContainText("3. Led Zeppelin — Whole Lotta Love (Remaster) (05:34)");
    // pochette distante sur la ligne audio + badge format Hi-Res
    await expect(rows.nth(0).locator(".row-ico img")).toHaveCount(1);
    await expect(rows.nth(0).locator(".fmt-badge")).toContainText("24b");

    // le sélecteur grille/liste reste disponible et conservé après clic
    await page.locator(".seg-btn[title='Grille']").click();
    await expect(page.locator(".content .grid .card")).toHaveCount(3);
    await expect(page.locator(".content .grid .card").nth(0).locator(".cover img")).toHaveCount(1);
  });

  test("album : pistes en liste avec pochettes", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Découvrir" }).click();
    await page.locator(".content .grid .card", { hasText: "Nouveautés" }).click();
    await page.locator(".content .grid .card", { hasText: "Dune (Live) — Hans Zimmer" }).click();
    const rows = page.locator(".content .browse-row");
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toContainText("1. Hans Zimmer — Main Title (03:12)");
    await expect(rows.nth(0).locator(".row-ico img")).toHaveCount(1);
  });

  test("Magazine -> Stories -> Actualités : article avec pochette (non jouable)", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Magazine" }).click();
    await page.locator(".content .grid .card", { hasText: "Stories" }).click();
    await page.locator(".content .grid .card", { hasText: "Actualités" }).click();
    const rows = page.locator(".content .browse-row");
    await expect(rows).toHaveCount(1);
    await expect(rows.nth(0)).toContainText("Qobuzissime : AMG");
    await expect(rows.nth(0).locator(".row-ico img")).toHaveCount(1);
  });

  test("Magazine -> Distinctions de la presse -> albums primés", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Magazine" }).click();
    await page.locator(".content .grid .card", { hasText: "Distinctions de la presse" }).click();
    const award = page.locator(".content .grid .card", { hasText: "Qobuzissime" });
    await expect(award.locator(".cover img")).toHaveCount(1);
    await award.click();
    const albums = page.locator(".content .grid .card", { hasText: "The Meeting — AMG" });
    await expect(albums).toHaveCount(1);
  });

  test("Favoris (user-library) -> Labels -> albums du label", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Favoris" }).click();
    const favs = page.locator(".content .grid .card");
    await expect(favs.filter({ hasText: "Playlists" })).toHaveCount(1);
    await expect(favs.filter({ hasText: "Récompenses" })).toHaveCount(1);
    await expect(favs.filter({ hasText: "Articles" })).toHaveCount(1);
    await favs.filter({ hasText: "Labels" }).click();
    await page.locator(".content .grid .card", { hasText: "Nonesuch" }).click();
    await expect(page.locator(".content .grid .card", { hasText: "At the Purchaser's Option — Rhiannon Giddens" })).toHaveCount(1);
  });
});
