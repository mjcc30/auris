import { expect, test } from "@playwright/test";

// #870 — fixes UI du matching Spotify issus des tests utilisateur :
// pochette distante portée par la piste (lue sur open.spotify.com), lien de
// la copie réellement jouée dans le panneau Infos, et icône de marque ouvrant
// la copie dans un onglet (panneau Infos + menu « Choisir une autre vidéo »).

const SPOTIFY_TRACK = {
  id: "sp870", title: "Never Gonna Give You Up", artist: "Rick Astley", album: "",
  album_artist: "Rick Astley", duration_secs: 213, track_number: null, disc_number: null,
  year: 1987, genre: null, uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT", source_id: "spotify",
  format: null, size_bytes: null, has_cover: false,
  external_url: "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
};

const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "yt", name: "YouTube", enabled: true, kind: "youtube" },
  { id: "mock-archive", name: "Internet Archive", enabled: true, kind: "archive" },
];

async function setup(page: any, track: any = SPOTIFY_TRACK) {
  await page.request.post("/api/__test/reset");
  await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
  await page.request.post("/api/player/play", { data: { queue: [track], index: 0 } });
  await page.goto("/");
}

test.describe("#870 pochette Spotify propagée jusqu'à l'affichage", () => {
  test("la cover_url de la piste s'affiche dans la barre de lecture", async ({ page }) => {
    await setup(page, { ...SPOTIFY_TRACK, cover_url: "/icon-192.png" });
    const img = page.locator("footer.player .cover img").first();
    await expect(img).toBeVisible();
    await expect(img).toHaveAttribute("src", "/icon-192.png");
  });

  test("le panneau Pochette affiche aussi la cover_url", async ({ page }) => {
    await setup(page, { ...SPOTIFY_TRACK, cover_url: "/icon-192.png" });
    await page.locator("footer.player .cover").click();
    const img = page.locator(".np-panel .np-cover img").first();
    await expect(img).toBeVisible();
    await expect(img).toHaveAttribute("src", "/icon-192.png");
  });

  test("sans cover_url, une piste spotify: reste sans pochette (inchangé)", async ({ page }) => {
    await setup(page);
    await expect(page.locator("footer.player .cover img")).toHaveCount(0);
  });
});

test.describe("#870 lien de la copie jouée dans le panneau Infos", () => {
  test("copie archive.org : le lien de l'item s'affiche", async ({ page }) => {
    await setup(page);
    await page.locator("footer.player .cover").click();
    await page.locator(".np-tab", { hasText: "Infos" }).click();
    const link = page.locator(".np-panel a[title='Ouvrir la copie dans un onglet']");
    await expect(link).toBeVisible();
    await expect(link).toHaveAttribute("href", "https://archive.org/details/KindOfBlue");
    await expect(link).toContainText("https://archive.org/details/KindOfBlue");
  });

  test("copie YouTube choisie : l'URL watch s'affiche (URI du choix mémorisé)", async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
    await page.request.put("/api/spotify/match", { data: { uri: SPOTIFY_TRACK.uri, chosen: "src://yt/video/dQw4w9WgXcQ" } });
    await page.request.post("/api/player/play", { data: { queue: [SPOTIFY_TRACK], index: 0 } });
    await page.goto("/");
    await page.locator("footer.player .cover").click();
    await page.locator(".np-tab", { hasText: "Infos" }).click();
    const link = page.locator(".np-panel a[title='Ouvrir la copie dans un onglet']");
    await expect(link).toBeVisible();
    await expect(link).toHaveAttribute("href", "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
    // le libellé de la copie suit la source du choix mémorisé
    await expect(page.locator(".np-panel")).toContainText("Spotify → YouTube (copie choisie)");
    // ne pas laisser le choix mémorisé fuiter dans les specs suivants :
    // __test/reset ne vide pas la mémoire des correspondances du mock
    await page.request.delete(`/api/spotify/match?uri=${encodeURIComponent(SPOTIFY_TRACK.uri)}`);
  });
});

test.describe("#870 ouvrir une copie dans un onglet depuis le menu de matching", () => {
  test("chaque candidat a un bouton qui ouvre sa page sans choisir la copie", async ({ page }) => {
    const puts: string[] = [];
    page.on("request", (r) => {
      if (r.method() === "PUT" && new URL(r.url()).pathname === "/api/spotify/match") puts.push(r.postData() ?? "");
    });
    // la page externe ouverte dans l'onglet est servie localement : YouTube
    // redirige les navigateurs automatisés vers un bot-check
    await page.context().route("https://www.youtube.com/**", (route) =>
      route.fulfill({ status: 200, contentType: "text/html", body: "<html>youtube mock</html>" }));
    await setup(page);
    await page.locator(".nav-item", { hasText: "File d'attente" }).click();
    await page.locator('button[aria-label="Choisir une autre vidéo"]').first().click();
    const open = page.locator(".ctx-menu button[aria-label='Ouvrir la copie dans un onglet']");
    await expect(open).toHaveCount(2); // les 2 copies YouTube du mock
    const pagePromise = page.context().waitForEvent("page");
    await open.first().click();
    const popup = await pagePromise;
    await expect(popup).toHaveURL("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
    await popup.close();
    // stopPropagation : le menu reste ouvert et aucun choix n'est mémorisé
    await expect(page.locator(".ctx-menu")).toBeVisible();
    await page.waitForTimeout(300);
    expect(puts).toHaveLength(0);
  });
});
