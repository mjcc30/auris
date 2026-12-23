import { expect, test, type Page } from "@playwright/test";

// #986: a genre or a decade opens from the home page, and Back returns to it.
// The routes below are mocked in the test: the service worker would bypass them.
test.use({ serviceWorkers: "block" });

const GENRES = ["Rap/Hip Hop", "R&B", "Chanson française"];
const track = (n: number) => ({
  id: `t${n}`, title: `Morceau ${n}`, artist: "Artiste Test", album: "Disque 1990", album_artist: "Artiste Test",
  duration_secs: 200, track_number: n, disc_number: 1, year: 1991, genre: GENRES.join("; "),
  uri: `auris://local/t${n}`, source_id: "local", format: null, size_bytes: null, has_cover: false,
});
const TRACKS = [track(1), track(2), track(3)];
const ALBUM = { id: "al1", title: "Disque 1990", artist: "Artiste Test", year: 1991, cover_track_id: null, track_count: 3 };

/** Queries of the track list requests, decoded. */
async function mockLibrary(page: Page): Promise<string[]> {
  const queries: string[] = [];
  const favs = { tracks: [] as string[], albums: [] as string[], artists: [] as string[] };
  await page.route("**/api/library/facets", (r) => r.fulfill({ json: {
    genres: GENRES.map((name) => ({ name, track_count: 3, album_count: 1, cover_url: null })),
    decades: [{ decade: 1990, track_count: 3, album_count: 1, cover_url: null }],
  } }));
  await page.route(/\/api\/library\/tracks\?/, (r) => {
    queries.push([...new URL(r.request().url()).searchParams].map(([k, v]) => `${k}=${v}`).join("&"));
    return r.fulfill({ json: TRACKS });
  });
  await page.route("**/api/library/albums", (r) => r.fulfill({ json: [ALBUM] }));
  await page.route("**/api/library/albums/al1", (r) => r.fulfill({ json: { album: ALBUM, tracks: TRACKS } }));
  await page.route("**/api/favorites", (r) => r.fulfill({ json: favs }));
  await page.route("**/api/favorites/toggle", (r) => {
    favs.tracks.push(r.request().postDataJSON().id);
    return r.fulfill({ json: {} });
  });
  return queries;
}

const card = (page: Page, rail: string, name: string) =>
  page.locator(".rail-sec", { has: page.locator("h2", { hasText: rail }) }).locator(".card", { hasText: name });
const title = (page: Page) => page.locator(".content h1");
const rows = (page: Page) => page.locator(".content table.tracks tbody tr");
const back = (page: Page) => page.locator(".content button", { hasText: "Retour" });

for (const width of [1280, 412]) {
  test.describe(`genre and decade views, ${width} px`, () => {
    test.use({ viewport: { width, height: width < 500 ? 915 : 800 } });

    let errors: string[];
    let queries: string[];
    test.beforeEach(async ({ page }) => {
      errors = [];
      page.on("pageerror", (e) => errors.push(e.message));
      // Playwright's WebKit for Windows has no Web Audio (Safari has it), and
      // the app unlocks it on the first click.
      await page.addInitScript(() => { window.AudioContext ??= class { state = "running"; } as never; });
      await page.request.post("/api/__test/reset");
      queries = await mockLibrary(page);
      await page.goto("/");
    });
    test.afterEach(() => { expect(errors).toEqual([]); });

    for (const [rail, name, heading, query] of [
      ["Genres", "Rap/Hip Hop", "Rap/Hip Hop", "genre=Rap/Hip Hop"],
      ["Genres", "R&B", "R&B", "genre=R&B"],
      ["Genres", "Chanson française", "Chanson française", "genre=Chanson française"],
      ["Décennies", "Années 1990", "Années 1990", "decade=1990"],
    ]) {
      test(`opens ${name} and Back returns to the home page`, async ({ page }) => {
        await card(page, rail, name).click();
        await expect(title(page)).toHaveText(heading);
        // Opened from a scrolled home page: the title and Back stay in sight.
        await expect(back(page)).toBeInViewport();
        await expect(rows(page)).toHaveCount(3);
        expect(queries).toContain(query);
        await back(page).click();
        await expect(title(page)).toHaveCount(0);
        await expect(card(page, rail, name)).toBeVisible();
      });
    }

    test("opens at the top again when the list comes from the cache", async ({ page }) => {
      // Enough rows for the view to be longer than the scrolled home page.
      await page.route(/\/api\/library\/tracks\?/, (r) => r.fulfill({ json: Array.from({ length: 60 }, (_, i) => track(i + 1)) }));
      await card(page, "Genres", "R&B").click();
      await expect(rows(page)).toHaveCount(60);
      await back(page).click();
      await card(page, "Décennies", "Années 1990").scrollIntoViewIfNeeded();
      await page.locator("main.content").evaluate((el) => { el.scrollTop = el.scrollHeight; });
      await card(page, "Genres", "R&B").evaluate((el: HTMLElement) => el.click());
      await expect(rows(page)).toHaveCount(60);
      await expect(back(page)).toBeInViewport();
    });

    test("plays the list, marks the playing row, keeps favorites and opens an album", async ({ page }) => {
      await card(page, "Genres", "R&B").click();
      const played = page.waitForRequest("**/api/player/play");
      await page.locator(".content button", { hasText: "Tout lire" }).click();
      expect((await played).postDataJSON().queue.map((t: { id: string }) => t.id)).toEqual(["t1", "t2", "t3"]);
      await expect(page.locator(".content [aria-current='true']")).toContainText("Morceau 1");

      const heart = rows(page).nth(1).locator(".fav-heart");
      await heart.click();
      await expect(heart).toHaveClass(/\bon\b/);

      await page.locator(".content .grid .card", { hasText: "Disque 1990" }).click();
      await expect(title(page)).toContainText("Disque 1990");
      await expect(rows(page)).toHaveCount(3);
    });

    test("says that the tracks could not be loaded", async ({ page }) => {
      await page.route(/\/api\/library\/tracks\?/, (r) => r.fulfill({ status: 500, json: { error: "disque absent" } }));
      await card(page, "Genres", "R&B").click();
      await expect(page.locator(".content .empty")).toHaveText("Impossible de charger les titres : disque absent");
      await back(page).click();
      await expect(card(page, "Genres", "R&B")).toBeVisible();
    });
  });
}
