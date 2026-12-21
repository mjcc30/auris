import { expect, test } from "@playwright/test";

// #852 — un lien album Spotify s'affiche comme une vue album : en-tête avec
// pochette, artiste, année et nombre de titres, puis la liste des pistes ;
// « Tout lire » met tout en file.

const ALBUM = "https://open.spotify.com/album/1ATL5GLyefJaxhQzSPVrLX";

test("un lien album affiche l'en-tête (pochette, artiste, année) et lit tout (#852)", async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Recherche" }).click();
  const hero = page.locator(".search-hero input");
  await hero.fill(ALBUM);
  await hero.press("Enter");

  const head = page.locator(".sp-head");
  await expect(head.locator("h2")).toHaveText("Spotify · album Scorpion");
  await expect(head.locator(".sp-meta")).toHaveText("Drake · 2018 · 2 titres");
  await expect(head.locator(".sp-cover img")).toBeVisible();

  await head.getByRole("button", { name: "Tout lire" }).click();
  await expect.poll(async () => (await (await page.request.get("/api/state")).json()).queue?.length ?? 0).toBe(2);
});

test("une playlist sans pochette garde un en-tête sans image (#852)", async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Recherche" }).click();
  const hero = page.locator(".search-hero input");
  await hero.fill("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M");
  await hero.press("Enter");
  await expect(page.locator(".sp-head h2")).toHaveText("Spotify · liste de lecture Playlist Test");
  await expect(page.locator(".sp-head .sp-meta")).toHaveText("2 titres");
  await expect(page.locator(".sp-cover img")).toHaveCount(0);
});
