import { expect, test } from "@playwright/test";

// #832 — sur un titre Spotify de la file, le menu « Choisir une autre vidéo »
// liste les copies candidates (source, titre, durée, écart de durée) ; le choix
// est mémorisé via PUT /api/spotify/match, avec « Oublier ce choix » (DELETE).

const SPOTIFY_URI = "spotify:track:4cOdK2wGLETKBW3PvgPWqT";

test.describe("menu « Choisir une autre vidéo » (#832)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    // une piste Spotify dans la file (le mock matérialise l'URI brute)
    await page.request.post("/api/queue/add", { data: { uri: SPOTIFY_URI, title: "Titre Spotify" } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "File d'attente" }).click();
    await expect(page.locator("table.tracks tbody tr")).toHaveCount(4);
  });

  test("le bouton n'apparaît que sur la ligne du titre Spotify", async ({ page }) => {
    const btn = page.locator('button[aria-label="Choisir une autre vidéo"]');
    await expect(btn).toHaveCount(1);
    // la piste Spotify est la 4e ligne (ajoutée en fin de file)
    await expect(page.locator("table.tracks tbody tr").nth(3).locator('button[aria-label="Choisir une autre vidéo"]')).toHaveCount(1);
    await expect(page.locator("table.tracks tbody tr").nth(0).locator('button[aria-label="Choisir une autre vidéo"]')).toHaveCount(0);
  });

  test("le menu liste les copies, mémorise le choix puis l'oublie", async ({ page }) => {
    const puts: string[] = [];
    const deletes: string[] = [];
    page.on("request", (r) => {
      const p = new URL(r.url()).pathname;
      if (r.method() === "PUT" && p === "/api/spotify/match") puts.push(r.postData() ?? "");
      if (r.method() === "DELETE" && p === "/api/spotify/match") deletes.push(r.url());
    });

    await page.locator('button[aria-label="Choisir une autre vidéo"]').click();
    const menu = page.locator(".ctx-menu");
    await expect(menu).toBeVisible();
    await expect(menu.locator(".ctx-title")).toContainText("Choisir une autre vidéo");
    // les 2 copies du mock : source, titre, durée, écart de durée
    await expect(menu.locator(".ctx-item", { hasText: "YouTube" })).toHaveCount(2);
    await expect(menu).toContainText("Never Gonna Give You Up (Official Video)");
    await expect(menu).toContainText("3:33");
    await expect(menu).toContainText("+17 s");
    // pas d'option « Oublier » tant qu'aucun choix n'est mémorisé
    await expect(menu.locator(".ctx-item", { hasText: "Oublier ce choix" })).toHaveCount(0);

    await test.step("When je choisis la version live", async () => {
      await menu.locator(".ctx-item", { hasText: "Live 1988" }).click();
    });
    await expect.poll(() => puts.length).toBe(1);
    expect(JSON.parse(puts[0])).toEqual({ uri: SPOTIFY_URI, chosen: "src://yt/video/live1988" });

    await test.step("Then la copie choisie est marquée et « Oublier ce choix » apparaît", async () => {
      await page.locator('button[aria-label="Choisir une autre vidéo"]').click();
      const menu2 = page.locator(".ctx-menu");
      await expect(menu2).toContainText(/choisie/i);
      await expect(menu2.locator(".ctx-item", { hasText: "Oublier ce choix" })).toHaveCount(1);
    });

    await test.step("When j'oublie le choix", async () => {
      await page.locator(".ctx-menu .ctx-item", { hasText: "Oublier ce choix" }).click();
    });
    await expect.poll(() => deletes.length).toBe(1);
    expect(deletes[0]).toContain(encodeURIComponent(SPOTIFY_URI));

    await test.step("Then plus de marque ni d'option « Oublier »", async () => {
      await page.locator('button[aria-label="Choisir une autre vidéo"]').click();
      const menu3 = page.locator(".ctx-menu");
      await expect(menu3.locator(".ctx-item", { hasText: "Oublier ce choix" })).toHaveCount(0);
      await expect(menu3).not.toContainText(/choisie/i);
    });
  });
});
