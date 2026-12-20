import { expect, test } from "@playwright/test";

// #832 — double-clic sur un titre = l'AJOUTER à la file (sans l'écraser).
// Avant le correctif, un double-clic envoyait click, click, dblclick et la
// dernière requête écrasait la file avec un seul titre (mesuré : queue_len=1).
// Le simple clic garde son comportement : lire à partir de ce titre.

async function openLibrary(page: import("@playwright/test").Page) {
  await page.request.post("/api/__test/reset");
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
  await expect(page.locator(".topbar-title")).toContainText("Bibliothèque");
  await expect(page.locator(".content table.tracks tbody tr")).toHaveCount(3);
}

const queueLen = async (page: import("@playwright/test").Page) =>
  (await (await page.request.get("/api/state")).json()).queue.length;

test.describe("Double-clic = ajouter à la file (#832)", () => {
  test("simple clic : lit à partir de ce titre (comportement inchangé)", async ({ page }) => {
    await openLibrary(page);
    await page.locator(".content table.tracks tbody tr").nth(1).click();
    // file tronquée au rang cliqué : Morceau Deux + Morceau Trois
    await expect.poll(() => queueLen(page)).toBe(2);
    await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Deux");
  });

  test("double-clic : ajoute le titre à la file sans la remplacer", async ({ page }) => {
    await openLibrary(page);
    const plays: string[] = [];
    page.on("request", (r) => {
      if (r.method() === "POST" && new URL(r.url()).pathname === "/api/player/play") plays.push(r.postData() ?? "");
    });
    await page.locator(".content table.tracks tbody tr").nth(0).dblclick();
    // la file initiale (3 titres) est conservée + le titre double-cliqué
    await expect.poll(() => queueLen(page)).toBe(4);
    const q = await (await page.request.get("/api/queue")).json();
    expect(q[3].title).toBe("Morceau Un");
    expect(q[3].uri).toBe("auris://local/t1");
    // aucun playQueue/playTrack n'a été envoyé : le simple clic a été annulé
    expect(plays).toHaveLength(0);
    await expect(page.locator(".toast")).toContainText("ajouté à la file d'attente");
  });

  test("double-clic sur un résultat Spotify : la file n'est plus écrasée à 1 titre", async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const hero = page.locator(".search-hero input");
    await hero.fill("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M");
    await hero.press("Enter");
    await expect(page.locator(".content h2", { hasText: "Spotify · liste de lecture Playlist Test" })).toBeVisible();
    await expect(page.locator("table.tracks tbody tr")).toHaveCount(2);
    const plays: string[] = [];
    page.on("request", (r) => {
      if (r.method() === "POST" && new URL(r.url()).pathname === "/api/player/play") plays.push(r.postData() ?? "");
    });
    // 2e ligne = la piste spotify:track:<id> du mock
    await page.locator("table.tracks tbody tr").nth(1).dblclick();
    // avant le correctif : queue_len=1 (la file était écrasée) ; après : 3 + 1
    await expect.poll(() => queueLen(page)).toBe(4);
    const q = await (await page.request.get("/api/queue")).json();
    expect(q[3].uri).toBe("spotify:track:4cOdK2wGLETKBW3PvgPWqT");
    expect(plays).toHaveLength(0);
  });
});
