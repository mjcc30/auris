import { expect, test, type Page } from "@playwright/test";

// #1198: Titles, Albums and Artists stay in view, right under the header, while a list scrolls.

test.use({ serviceWorkers: "block" }); // the service worker answers before page.route

const many = <T,>(n: number, make: (i: number) => T): T[] => Array.from({ length: n }, (_, i) => make(i));
const track = (i: number) => ({
  id: `t${i}`, uri: `src://s/${i}.flac`, title: `Titre ${i}`, artist: "Artiste", album: "Album", source_id: "s", duration_secs: 60, format: null, has_cover: false,
});
const albums = many(400, (i) => ({ id: `a${i}`, title: `Album ${i}`, artist: "Artiste", year: 2000, cover_track_id: null, track_count: i ? 12 : 1, duration_secs: 60 }));
const LISTS = [["Titres", ".tracks tbody tr"], ["Albums", ".grid .card"], ["Artistes", ".artist-card"]] as const;

async function openLibrary(page: Page, textScale = "default", language = "fr") {
  await page.request.post("/api/__test/reset");
  await page.request.put("/api/settings", { data: { appearance: { theme: "dark", accent: "#D4AF37", language, background: null, text_scale: textScale } } });
  const answers: Record<string, unknown> = {
    "/api/library/tracks/page": { total: 200, items: many(200, track) },
    "/api/library/albums": albums,
    "/api/library/albums/a200": { album: albums[200], cover_url: null, tracks: many(80, track) },
    "/api/library/artists": many(400, (i) => ({ id: `ar${i}`, name: `Artiste ${i}`, album_count: 1 })),
  };
  await page.route("**/api/library/**", (route) => {
    const answer = answers[new URL(route.request().url()).pathname];
    return answer ? route.fulfill({ json: answer }) : route.fallback();
  });
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Bibliothèque" }).dispatchEvent("click"); // in the closed side bar on a phone
  await expect(page.locator(LISTS[0][1])).toHaveCount(200);
}

const tab = (page: Page, label: string) => page.locator("main.content .seg-btn", { hasText: label });
const top = (page: Page) => page.locator("main.content").evaluate((el) => Math.round(el.scrollTop));
async function scrollTo(page: Page, y: number) {
  await page.locator("main.content").evaluate((el, to) => { el.scrollTop = to; }, y);
  await expect.poll(() => top(page)).toBe(y);
  await page.waitForTimeout(100); // the scroll event
}

/** In pixels of the screen: the space between the header and the bar (negative: one covers the
 * other), what is missing on the sides, and the buttons something else covers. */
const bar = (page: Page) => page.locator("main.content").evaluate((content) => {
  const box = content.getBoundingClientRect();
  const header = content.querySelector(".topbar")!.getBoundingClientRect();
  const seg = content.querySelector(".seg")!;
  const r = seg.parentElement!.getBoundingClientRect();
  const covered = [...seg.children].filter((b) => {
    const { left, right, top, bottom } = b.getBoundingClientRect();
    return ![top + 1, bottom - 1].every((y) => b.contains(document.elementFromPoint((left + right) / 2, y)));
  });
  return { gap: r.top - Math.max(header.bottom, box.top), sides: r.left - box.left + (box.right - r.right), top: r.top, bottom: r.bottom, height: r.height, covered: covered.map((b) => b.textContent) };
});

async function rightUnderTheHeader(page: Page) {
  await expect.poll(async () => (await bar(page)).covered).toEqual([]);
  const { gap } = await bar(page);
  expect(gap).toBeLessThanOrEqual(0);
  expect(gap).toBeGreaterThan(-3);
}

for (const width of [360, 412, 700, 1280]) {
  test(`the three lists stay one press away at ${width} px`, async ({ page }) => {
    await page.setViewportSize({ width, height: width < 800 ? 740 : 800 });
    await openLibrary(page);
    for (const [i, [label, items]] of LISTS.entries()) {
      await tab(page, label).click({ timeout: 2000 });
      await expect(page.locator(items).nth(199)).toBeAttached();
      await scrollTo(page, 3000);
      await rightUnderTheHeader(page);
      // A press on each of the others, where the list stands.
      const next = LISTS[(i + 1) % 3][0];
      await tab(page, next).click({ trial: true, timeout: 2000 });
      await tab(page, LISTS[(i + 2) % 3][0]).click({ trial: true, timeout: 2000 });
      expect(await top(page)).toBe(3000);
    }
  });
}

test.describe("whatever the height of the header", () => {
  for (const scale of ["small", "large", "xlarge"]) {
    test(`text size ${scale}`, async ({ page }) => {
      for (const width of [360, 1280]) {
        await page.setViewportSize({ width, height: 800 });
        await openLibrary(page, scale);
        await scrollTo(page, 1000);
        await rightUnderTheHeader(page);
      }
    });
  }

  test("the search field open, then closed, a header made taller, a screen turned", async ({ page }) => {
    await page.setViewportSize({ width: 412, height: 740 });
    await openLibrary(page);
    await scrollTo(page, 1000);
    await page.locator(".topbar-search button").click();
    await expect(page.locator(".topbar-search input")).toBeFocused();
    await rightUnderTheHeader(page);
    await page.keyboard.press("Escape");
    await rightUnderTheHeader(page);
    // As a notch would (env(safe-area-inset-top)), or a longer title.
    await page.addStyleTag({ content: ".topbar { padding-top: 59.5px !important; }" });
    await rightUnderTheHeader(page);
    await page.setViewportSize({ width: 740, height: 600 });
    await rightUnderTheHeader(page);
  });
});

test("the bar spans the page, and its menus stand above it", async ({ page }) => {
  for (const width of [360, 1280]) {
    await page.setViewportSize({ width, height: 740 });
    await openLibrary(page);
    await scrollTo(page, 1000);
    const scrollbar = await page.locator("main.content").evaluate((el) => (el as HTMLElement).offsetWidth - el.clientWidth);
    expect(Math.abs((await bar(page)).sides - scrollbar)).toBeLessThan(1);
    // Of a row next to the bar, the menu opens over whatever stands there.
    await page.locator(".row-actions button[title='Options du morceau']").nth(20).click();
    await expect(page.locator(".ctx-menu")).toBeVisible();
    expect(await tab(page, "Titres").evaluate((b) => {
      const r = b.getBoundingClientRect();
      return b.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
    })).toBe(false); // the layer that closes the menu covers the bar
    await page.keyboard.press("Escape");
  }
});

test("each list keeps its place, also when it is changed while scrolled", async ({ page }) => {
  await page.setViewportSize({ width: 412, height: 740 });
  await openLibrary(page);
  const places = { Titres: 3000, Albums: 2000, Artistes: 1500 };
  for (const [label, items] of LISTS) {
    await tab(page, label).click({ timeout: 2000 });
    await expect(page.locator(items).nth(199)).toBeAttached();
    expect(await top(page)).toBe(0); // a list never seen opens at its top
    await scrollTo(page, places[label]);
  }
  for (const [label] of LISTS) {
    await tab(page, label).click({ timeout: 2000 });
    await expect.poll(() => top(page)).toBe(places[label]);
  }
  // Back from an album: the same place. The page of the album has no such bar.
  await tab(page, "Albums").click();
  await expect(page.locator(LISTS[1][1])).toHaveCount(400); // drawn in parts (#1015)
  await page.locator(".card .t", { hasText: /^Album 200$/ }).evaluate((t) => t.scrollIntoView({ block: "center" }));
  await page.waitForTimeout(200);
  const left = await top(page);
  await page.locator(".card .t", { hasText: /^Album 200$/ }).click();
  await expect(page.locator("h1")).toContainText("Album 200");
  await expect(page.locator(LISTS[0][1])).toHaveCount(80);
  await expect(page.locator("main.content .seg")).toHaveCount(0);
  await page.getByRole("button", { name: "Retour" }).click();
  await expect.poll(() => top(page)).toBe(left);
});

test("nothing stays hidden under the bar", async ({ page }) => {
  for (const viewport of [{ width: 360, height: 740 }, { width: 1280, height: 800 }]) {
    await page.setViewportSize(viewport);
    await openLibrary(page);
    // At the top: the names of the columns and the first row.
    const head = (await page.locator(".tracks thead").boundingBox())!;
    expect(head.y).toBeGreaterThanOrEqual((await bar(page)).bottom);

    const rows = page.locator(LISTS[0][1]);
    // Row after row upwards with the keyboard: what has the focus is never under the bar.
    await rows.nth(100).locator("button").first().focus();
    for (let i = 0; i < 24; i++) {
      await page.keyboard.press("Shift+Tab");
      const y = await page.evaluate(() => document.activeElement!.getBoundingClientRect().top);
      expect(y).toBeGreaterThanOrEqual((await bar(page)).bottom - 1);
    }
  }
});

test("the focus on the bar or in the search field does not move the list", async ({ page }) => {
  await page.setViewportSize({ width: 412, height: 740 });
  await openLibrary(page);
  await scrollTo(page, 3000);
  await tab(page, "Titres").focus();
  expect(await top(page)).toBe(3000);
  await page.keyboard.press("Tab");
  await expect(tab(page, "Albums")).toBeFocused();
  expect(await top(page)).toBe(3000);
  await page.locator(".topbar-search button").click();
  await expect(page.locator(".topbar-search input")).toBeFocused();
  // The field is taller than the button: the browser may keep the rows still instead.
  expect(Math.abs((await top(page)) - 3000)).toBeLessThanOrEqual(20);
});

test("the bar speaks the language of the app", async ({ page }) => {
  // The mock server has an empty pack: these words only, the rest stays French.
  await page.route("**/api/packs/locale/en.json", (route) => route.fulfill({ json: { Titres: "Tracks", Artistes: "Artists" } }));
  await openLibrary(page, "default", "en");
  await expect(page.locator("main.content .seg-btn")).toHaveText(["Tracks", "Albums", "Artists"]);
});

test("the album cards count their tracks in the language of the app", async ({ page }) => {
  await page.route("**/api/packs/locale/en.json", (route) => route.fulfill({ path: "public/locales/en.json" }));
  await openLibrary(page, "default", "en");
  await tab(page, "Albums").click();
  const counts = page.locator(".grid .card .s");
  await expect(counts.nth(0)).toHaveText("Artiste · 1 track · 1:00");
  await expect(counts.nth(1)).toHaveText("Artiste · 12 tracks · 1:00");
});

test("a phone on its side keeps room for the list", async ({ page }) => {
  await page.setViewportSize({ width: 740, height: 360 });
  await openLibrary(page);
  const seen = () => page.locator("main.content").evaluate((el) => el.getBoundingClientRect().height);
  await scrollTo(page, 1000);
  const { covered, bottom, top: start } = await bar(page);
  expect(covered).toEqual([]);
  const box = (await page.locator("main.content").boundingBox())!;
  // The header leaves, the bar takes its place: more of the list than with the header alone.
  expect(start - box.y).toBeLessThan(1);
  expect(bottom - box.y).toBeLessThan((await seen()) / 3);
  // Turned upright, both are there.
  await page.setViewportSize({ width: 360, height: 740 });
  await rightUnderTheHeader(page);
});
