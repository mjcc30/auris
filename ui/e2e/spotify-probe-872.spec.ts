import { expect, test } from "@playwright/test";

// #872 — sonde Spotify sans compte (extraits 30 s via pages embed) : un lien
// collé dans la Recherche propose « Écouter les extraits 30 s » (probe_uri
// renvoyé par /api/spotify/resolve quand une source spotifyprobe active
// existe), qui ouvre l'arbre de la sonde dans Parcourir — pistes jouables avec
// pochettes distantes — et joue l'extrait au clic.

const PLAYLIST = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
const TRACK_URI = "src://mock-sp/track/4cOdK2wGLETKBW3PvgPWqT";
const PROBE = { id: "mock-sp", name: "Spotify (30 s)", kind: "spotifyprobe", enabled: true };

test("un lien Spotify ouvre le parcours de la sonde et joue un extrait (#872)", async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.request.post("/api/__test/mock-sources", { data: { sources: [PROBE], health: {} } });
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Recherche" }).click();
  const hero = page.locator(".search-hero input");
  await hero.fill(PLAYLIST);
  await hero.press("Enter");
  await expect(page.locator(".content h2", { hasText: "Spotify · liste de lecture Playlist Test" })).toBeVisible();

  // le bouton n'existe que parce que la sonde est configurée (probe_uri)
  const btn = page.getByRole("button", { name: "Écouter les extraits 30 s" });
  await expect(btn).toBeVisible();
  await btn.click();

  // Parcourir ouvert sur le chemin de la sonde : les 2 pistes du mock
  await expect(page.locator(".crumb")).toContainText("Spotify (30 s)");
  const cards = page.locator(".grid .card");
  await expect(cards).toHaveCount(2);
  // pochettes distantes (#872) : une image par piste servie par /api/browse/cover
  await expect(page.locator(".grid .card img")).toHaveCount(2);

  // clic sur une piste -> lecture de l'extrait 30 s (le mock matérialise l'URI)
  await cards.first().click();
  await expect.poll(async () => (await (await page.request.get("/api/state")).json()).current?.uri).toBe(TRACK_URI);
});

test("sans source sonde, pas de bouton extraits (#872)", async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Recherche" }).click();
  const hero = page.locator(".search-hero input");
  await hero.fill(PLAYLIST);
  await hero.press("Enter");
  await expect(page.locator(".content h2", { hasText: "Spotify · liste de lecture Playlist Test" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Écouter les extraits 30 s" })).toHaveCount(0);
});

test("la racine de la sonde affiche l'aide qui renvoie vers la Recherche (#872)", async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.request.post("/api/__test/mock-sources", { data: { sources: [PROBE], health: {} } });
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Parcourir" }).click();
  await page.locator(".grid .card", { hasText: "Spotify (30 s)" }).first().click();
  await expect(page.locator(".content")).toContainText("Collez un lien Spotify");
  await expect(page.locator(".content")).toContainText("Recherche");
});
