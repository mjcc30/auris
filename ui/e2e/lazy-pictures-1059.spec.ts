import { expect, test, type Page } from "@playwright/test";

// #1059: opening a long list asks only the pictures on the screen and just after
// it. The list is also opened a second time: browsers used to ask again, at once,
// every picture they still had in memory. No page.route here: it switches off the
// browser caches, and the defect with them.

test.use({ serviceWorkers: "block" });
test.setTimeout(60_000); // two openings and a whole list to read

const PICTURE = /\/api\/library\/(cover|album_image|artist_image)\//;
const LISTS = [
  { name: "Artistes", card: ".artist-card", box: ".artist-cover", count: 805 },
  { name: "Albums", card: ".grid .card", box: ".cover", count: 1289 },
];
const SIZES = [{ width: 412, height: 892 }, { width: 1280, height: 800 }];

test.beforeEach(async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.request.post("/api/__test/mock-library", { data: { artists: 805, albums: 1289 } });
});
test.afterEach(async ({ page }) => { await page.request.post("/api/__test/reset"); });

/** Opens the list in a new document; returns how many pictures it asks in a second. */
async function openList(page: Page, list: (typeof LISTS)[number]) {
  await page.goto("/");
  const phone = (page.viewportSize()?.width ?? 0) < 880;
  await page.locator(phone ? ".tabbar .tab-item" : ".nav-item", { hasText: "Bibliothèque" }).click();
  await expect(page.locator(".content table.tracks tbody tr").first()).toBeVisible();
  let asked = 0;
  const count = (r: { url: () => string }) => { if (PICTURE.test(r.url())) asked++; };
  page.on("request", count);
  await page.locator(".seg-btn", { hasText: list.name }).click();
  await expect(page.locator(`.content ${list.card}`)).toHaveCount(list.count);
  await page.waitForTimeout(1000);
  page.off("request", count);
  return asked;
}

/** Scrolls to the end, each screen drawn once, and waits for the last pictures. */
async function readToTheEnd(page: Page, box: string) {
  await page.locator("main.content").evaluate(async (main) => {
    for (let y = 0; y < main.scrollHeight; y += main.clientHeight) {
      main.scrollTop = y;
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    }
    main.scrollTop = main.scrollHeight;
  });
  await expect.poll(() => page.locator(`.content ${box} img`).evaluateAll((imgs) =>
    (imgs as HTMLImageElement[]).filter((i) => !i.complete || !i.naturalWidth).length)).toBe(0);
}

for (const size of SIZES) {
  for (const list of LISTS) {
    test(`${list.name} at ${size.width} px asks only the pictures near the screen`, async ({ page }) => {
      await page.setViewportSize(size);
      const first = await openList(page, list);
      expect(first).toBeGreaterThan(0);
      expect(first).toBeLessThan(80);

      const height = await page.locator("main.content").evaluate((el) => el.scrollHeight);
      await readToTheEnd(page, list.box);
      // Every entry has its picture, but the one that has none anywhere: an icon.
      await expect(page.locator(`.content ${list.box} img`)).toHaveCount(list.count - 1);
      await expect(page.locator(`.content ${list.card}`).nth(701).locator(`${list.box} > svg`)).toHaveCount(1);
      await expect(page.locator(`.content ${list.card}`).nth(700).locator("img")).toHaveAttribute("src", /_image\/big-700$/);
      expect(await page.locator("main.content").evaluate((el) => el.scrollHeight)).toBe(height);

      const again = await openList(page, list);
      expect(again).toBeGreaterThan(0);
      expect(again).toBeLessThan(80);
    });
  }
}
