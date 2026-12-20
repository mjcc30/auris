import { expect, test } from "@playwright/test";

// #833 — piste Spotify hors bibliothèque : la source de la copie jouée est
// visible (badge dans la barre de lecture + bloc « Source » du panneau Infos),
// l'erreur des paroles ne pollue plus l'onglet Infos, et les résultats
// « sources externes » affichent les meta de la source (artiste · album · durée).

const SPOTIFY_TRACK = {
  id: "sp833", title: "Never Gonna Give You Up", artist: "Rick Astley", album: "",
  album_artist: "Rick Astley", duration_secs: 213, track_number: null, disc_number: null,
  year: 1987, genre: null, uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT", source_id: "spotify",
  format: null, size_bytes: null, has_cover: false,
  external_url: "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
};

const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "mock-archive", name: "Internet Archive", enabled: true, kind: "archive" },
  { id: "mock-deezer", name: "Deezer · extraits 30 s", enabled: true, kind: "deezer" },
];

async function setup(page: any) {
  await page.request.post("/api/__test/reset");
  await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
  // jouer une piste Spotify (hors bibliothèque) : le mock la résout vers une
  // copie archive.org (state.resolved, origin « search »)
  await page.request.post("/api/player/play", { data: { queue: [SPOTIFY_TRACK], index: 0 } });
  await page.goto("/");
}

test.describe("#833 source de la piste en lecture", () => {
  test("la barre de lecture porte le badge de la copie résolue", async ({ page }) => {
    await setup(page);
    const badge = page.locator("footer.player .src-badge").first();
    await expect(badge).toBeVisible();
    await expect(badge).toHaveAttribute("title", "Spotify → Internet Archive (copie trouvée)");
  });

  test("le panneau Infos affiche la source de la copie, sans « piste introuvable »", async ({ page }) => {
    await setup(page);
    await page.locator("footer.player .cover").click();
    await page.locator(".np-tab", { hasText: "Infos" }).click();
    const panel = page.locator(".np-panel");
    await expect(panel.locator(".np-h", { hasText: "Source" })).toBeVisible();
    await expect(panel).toContainText("Spotify → Internet Archive (copie trouvée)");
    await expect(panel).toContainText("Ouvrir sur le site de la source");
    await expect(panel).not.toContainText("piste introuvable");
  });

  test("une copie choisie par l'utilisateur est distinguée (origin « chosen »)", async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
    await page.request.put("/api/spotify/match", { data: { uri: SPOTIFY_TRACK.uri, chosen: "src://mock-archive/file/KindOfBlue/01 - So What.mp3" } });
    await page.request.post("/api/player/play", { data: { queue: [SPOTIFY_TRACK], index: 0 } });
    await page.goto("/");
    const badge = page.locator("footer.player .src-badge").first();
    await expect(badge).toHaveAttribute("title", "Spotify → Internet Archive (copie choisie)");
  });

  test("les résultats « sources externes » affichent les meta de la source", async ({ page }) => {
    await setup(page);
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const hero = page.locator(".search-hero input");
    await hero.fill("never gonna");
    await hero.press("Enter");
    const row = page.locator(".content table.tracks tbody tr", { hasText: "Never Gonna Give You Up" }).first();
    await expect(row).toBeVisible();
    await expect(row).toContainText("Rick Astley · Whenever You Need Somebody · 3:33");
  });
});

test.describe("#833 erreurs paroles / infos séparées", () => {
  // le service worker court-circuiterait page.route (pattern des autres specs)
  test.use({ serviceWorkers: "block" });

  test("l'échec des paroles reste dans l'onglet Paroles, pas dans Infos", async ({ page }) => {
    await page.route("**/api/lyrics/*", (route) =>
      route.fulfill({ status: 400, contentType: "application/json", body: JSON.stringify({ error: "piste introuvable: sp833" }) }));
    await setup(page);
    await page.locator("footer.player .cover").click();
    await page.locator(".np-tab", { hasText: "Infos" }).click();
    const panel = page.locator(".np-panel");
    // l'onglet Infos ne doit pas afficher l'erreur des paroles
    await expect(panel).not.toContainText("piste introuvable");
    // … mais l'onglet Paroles la montre
    await page.locator(".np-tab", { hasText: "Paroles" }).click();
    await expect(panel).toContainText("piste introuvable: sp833");
  });
});
