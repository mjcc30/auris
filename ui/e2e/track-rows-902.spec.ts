import { expect, test, type Page } from "@playwright/test";

// #902: a track row stays on one line on desktop, and no text, however long,
// pushes the actions out of the content column.

const LONG_WORD = "Supercalifragilisticexpialidocious".repeat(4);
const LONG_TEXT = "A very long generated title that keeps going and going, well past any column of the table";

const track = (id: string, title: string, over: Record<string, unknown> = {}) => ({
  id, title, artist: "Test Artist", album: "Test Album", album_artist: "Test Artist",
  duration_secs: 201, uri: `auris://local/${id}`, source_id: "local",
  format: { kind: "pcm", bits: 24, sample_rate: 96000 }, has_cover: false, ...over,
});
const TRACKS = [
  track("a", "Short"),
  track("b", LONG_TEXT, { artist: LONG_TEXT, album: LONG_TEXT, ai_flag: true }),
  track("c", LONG_WORD, { artist: LONG_WORD, album: LONG_WORD }),
];
const PLAYLIST = { id: "p902", name: "Long rows", track_ids: TRACKS.map((t) => t.id), rules: null };

const nav = (page: Page, label: string) => page.evaluate((l) => {
  const items = [...document.querySelectorAll<HTMLElement>(".nav-item")];
  items.find((e) => e.textContent?.trim().startsWith(l))!.click();
}, label);

// The library has 4 actions, a playlist 5 (the longest set), the queue 3.
const VIEWS: [string, (page: Page) => Promise<void>][] = [
  ["library", async (page) => { await nav(page, "Bibliothèque"); }],
  ["playlist", async (page) => {
    await nav(page, "Listes de lecture");
    await page.locator(".content .card", { hasText: PLAYLIST.name }).click();
  }],
  ["queue", async (page) => { await nav(page, "File d'attente"); }],
];

async function open(page: Page, width: number, view: (page: Page) => Promise<void>) {
  await page.setViewportSize({ width, height: width < 500 ? 915 : 900 });
  await page.goto("/");
  await expect(page.locator(".topbar-title").first()).toBeVisible();
  await view(page);
  await expect(page.locator(".content table.tracks tbody tr")).toHaveCount(TRACKS.length);
  await expect(page.locator(".content table.tracks tbody tr").nth(2)).toContainText(LONG_WORD);
}

const probe = (page: Page) => page.evaluate(() => {
  const content = document.querySelector(".content")!;
  const limit = content.getBoundingClientRect().right;
  const rows = [...content.querySelectorAll("table.tracks tbody tr")];
  const buttons = rows.flatMap((r) => [...r.querySelectorAll("td:last-child button")]);
  return {
    heights: rows.map((r) => Math.round(r.getBoundingClientRect().height)),
    buttonsPerRow: rows[0].querySelectorAll("td:last-child button").length,
    buttonsOut: buttons.filter((b) => b.getBoundingClientRect().right > limit + 1).length,
    overflow: content.scrollWidth - content.clientWidth,
    pageOverflow: document.documentElement.scrollWidth - window.innerWidth,
  };
});

test.use({ serviceWorkers: "block" });

test.describe("track rows (#902)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/player/play", { data: { queue: TRACKS, index: 0 } });
    await page.context().route("**/api/library/tracks/page*", (r) => r.fulfill({ json: { total: TRACKS.length, items: TRACKS } }));
    await page.context().route("**/api/playlists", (r) => r.fulfill({ json: [PLAYLIST] }));
    await page.context().route(`**/api/playlists/${PLAYLIST.id}`, (r) => r.fulfill({ json: { playlist: PLAYLIST, tracks: TRACKS } }));
  });
  test.afterAll(async ({ request }) => {
    await request.post("/api/__test/reset");
  });

  for (const width of [700, 1280, 1440, 1920]) {
    for (const [name, view] of VIEWS) {
      test(`${name} at ${width}px: rows of one line, actions inside the page`, async ({ page }) => {
        await open(page, width, view);
        const m = await probe(page);
        for (const h of m.heights) expect(h, `row heights ${m.heights}`).toBeLessThanOrEqual(72);
        expect(m.buttonsPerRow).toBe({ library: 4, playlist: 5, queue: 3 }[name]);
        expect(m.buttonsOut, "buttons cut by the content column").toBe(0);
        expect(m.overflow).toBeLessThanOrEqual(0);
        expect(m.pageOverflow).toBeLessThanOrEqual(0);
      });
    }
  }

  for (const [name, view] of VIEWS) {
    test(`${name} at 412px: an unbroken title does not widen the page`, async ({ page }) => {
      await open(page, 412, view);
      const m = await probe(page);
      expect(m.buttonsOut, "buttons cut by the content column").toBe(0);
      expect(m.overflow).toBeLessThanOrEqual(0);
      expect(m.pageOverflow).toBeLessThanOrEqual(0);
    });
  }

  // With the side bar and its five actions, a narrow table drops secondary
  // columns instead of cutting every title down to a few letters.
  for (const [width, format, album] of [[700, false, false], [1080, false, true], [1280, true, true]] as const) {
    test(`playlist at ${width}px: the title keeps at least 120px`, async ({ page }) => {
      await open(page, width, VIEWS[1][1]);
      const table = page.locator(".content table.tracks");
      await expect(table.locator("th", { hasText: "Format" })).toBeVisible({ visible: format });
      await expect(table.locator("th", { hasText: "Album" })).toBeVisible({ visible: album });
      const title = (await table.locator("tbody .cell-title").first().boundingBox())!;
      expect(title.width).toBeGreaterThanOrEqual(120);
    });
  }

  test("a long title ends with an ellipsis, keeps its AI badge and stays readable on hover", async ({ page }) => {
    await open(page, 1280, VIEWS[0][1]);
    const row = page.locator(".content table.tracks tbody tr").nth(1);
    const name = row.locator(".cell-name");
    await expect(name).toHaveAttribute("title", LONG_TEXT);
    const cut = await name.evaluate((el) => ({ cut: el.scrollWidth > el.clientWidth, overflow: getComputedStyle(el).textOverflow }));
    expect(cut).toEqual({ cut: true, overflow: "ellipsis" });
    const badge = (await row.locator(".badge.ai").boundingBox())!;
    const cell = (await row.locator(".cell-title").boundingBox())!;
    expect(badge.width).toBeGreaterThan(0);
    expect(badge.x + badge.width).toBeLessThanOrEqual(cell.x + cell.width + 1);
  });
});
