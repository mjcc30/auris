import { expect, test, type Page } from "@playwright/test";

// #903: every track list marks the playing track, follows the next one without
// reloading the view, and position updates do not redraw its rows.

test.use({ serviceWorkers: "block" });

/** Counts the rendered body rows, as React DevTools would see them. */
const countRowRenders = () => {
  const seen = new WeakSet<object>();
  const w = window as unknown as Record<string, unknown> & { __rowRenders: number };
  w.__rowRenders = 0;
  type Fiber = { type: unknown; memoizedProps: { onClick?: unknown } | null; child: Fiber | null; sibling: Fiber | null };
  const walk = (first: Fiber | null) => {
    for (let f = first; f; f = f.sibling) {
      if (f.type === "tr" && f.memoizedProps?.onClick && !seen.has(f.memoizedProps)) {
        seen.add(f.memoizedProps);
        w.__rowRenders++;
      }
      walk(f.child);
    }
  };
  w.__REACT_DEVTOOLS_GLOBAL_HOOK__ = {
    supportsFiber: true, renderers: new Map(), checkDCE() {}, inject: () => 1,
    onScheduleFiberRoot() {}, onCommitFiberUnmount() {}, onPostCommitFiberRoot() {},
    onCommitFiberRoot: (_: number, root: { current: Fiber }) => walk(root.current),
  };
};

const nav = (page: Page, label: string) => page.locator(".nav-item", { hasText: label }).click();
const marked = (page: Page) => page.locator(".content [aria-current='true']");
const rows = (page: Page) => page.locator(".content table.tracks tbody tr");
const renders = (page: Page) => page.evaluate(() => (window as unknown as { __rowRenders: number }).__rowRenders);

test.beforeEach(async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.addInitScript(countRowRenders);
  await page.goto("/");
});

test("the mark follows the track, without reloading or redrawing the list", async ({ page }) => {
  await nav(page, "Bibliothèque");
  // The Library chunk is lazy: until it loads, Home's track table is still in the DOM.
  await expect(page.locator(".content button", { hasText: "Artistes" })).toBeVisible();
  await expect(rows(page)).toHaveCount(3);
  await expect(marked(page)).toHaveCount(1);
  await expect(marked(page)).toContainText("Morceau Un");

  let libraryReads = 0;
  page.on("request", (r) => { if (r.url().includes("/api/library/tracks")) libraryReads++; });
  const second = await rows(page).nth(1).elementHandle();

  await page.request.post("/api/player/next");
  await expect(marked(page)).toContainText("Morceau Deux");
  await expect(marked(page)).toHaveCount(1);
  expect(await second!.evaluate((el) => el.isConnected && el.classList.contains("playing"))).toBe(true);
  expect(libraryReads).toBe(0);

  const before = await renders(page);
  expect(before).toBeGreaterThan(0);
  for (const secs of [20, 40, 60, 80]) {
    await page.request.post("/api/player/seek", { data: { secs } });
    await expect(page.locator("footer.player")).toContainText(`${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`);
  }
  expect(await renders(page)).toBe(before);

  await page.request.post("/api/player/pause");
  await expect(marked(page)).toContainText("Morceau Deux");
  await page.request.post("/api/player/stop");
  await expect(marked(page)).toHaveCount(0);
});

test("a click plays the row that was clicked, even if the results change meanwhile", async ({ page }) => {
  const track = (title: string) => ({ id: title.toLowerCase(), uri: `/music/${title}.flac`, title, artist: "A", album: "B", source_id: "mock-local" });
  const results = (titles: string[]) => {
    const none = { total: 0, items: [] };
    return { albums: none, artists: none, playlists: none, radios: none, sources: none, tracks: { total: titles.length, items: titles.map(track) } };
  };
  let release = () => {};
  const held = new Promise<void>((resolve) => { release = resolve; });
  let secondAsked = false;
  await page.route("**/api/library/search*", async (route) => {
    if (new URL(route.request().url()).searchParams.get("q") === "first") {
      return route.fulfill({ json: results(["Alpha", "Bravo", "Charlie"]) });
    }
    secondAsked = true;
    await held;
    await route.fulfill({ json: results(["Zed", "Alpha", "Bravo", "Charlie"]) });
  });

  await nav(page, "Bibliothèque");
  await page.locator(".topbar-search .icon-btn").click();
  const input = page.locator(".topbar-search input");
  await input.fill("first");
  await input.press("Enter");
  await expect(rows(page).first()).toContainText("Alpha");
  await input.fill("second");
  await expect.poll(() => secondAsked).toBe(true);

  // the answer lands while the single click is still waiting for a second one
  const played = page.waitForRequest("**/api/player/play");
  await rows(page).nth(1).locator(".cell-name").click();
  release();
  await expect(rows(page)).toHaveCount(4);
  expect((await played).postDataJSON().queue[0].title).toBe("Bravo");
});

test("Browse marks the playing file in the grid and in the list", async ({ page }) => {
  await page.request.post("/api/__test/mock-sources", { data: { sources: [{ id: "mock-local", name: "Ma musique", enabled: true, kind: "local" }], health: {} } });
  await page.reload();
  await nav(page, "Parcourir");
  await page.locator(".content .card", { hasText: "Ma musique" }).click();
  await page.locator(".content .card", { hasText: "Morceau Un.flac" }).click();
  await expect(marked(page)).toHaveCount(1);
  await expect(marked(page)).toHaveClass(/\bcard\b.*\bplaying\b/);
  await expect(marked(page)).toContainText("Morceau Un.flac");

  await page.getByTitle("Liste", { exact: true }).click();
  await expect(marked(page)).toHaveClass(/\bbrowse-row\b.*\bplaying\b/);
  await expect(marked(page)).toContainText("Morceau Un.flac");
  // the left bar, as on the track tables
  expect(await marked(page).evaluate((el) => getComputedStyle(el).boxShadow)).toContain("3px 0px 0px 0px inset");
});
