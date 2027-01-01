import { expect, type Locator, type Page, test } from "@playwright/test";

// #1135: readable track names in Browse, and the name of the album in the path.

const SOURCES = [
  { id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" },
  { id: "mock-arch2", name: "archive.org", enabled: true, kind: "archive" },
];

const nav = (page: Page, label: string) =>
  page.evaluate((lbl) => {
    [...document.querySelectorAll<HTMLElement>(".nav-item")].find((el) => el.textContent?.trim().startsWith(lbl))?.click();
  }, label);
const card = (page: Page, text: string) => page.locator(".content .card", { hasText: text }).first().click();

async function openBestSeller(page: Page, name: string) {
  await nav(page, "Parcourir");
  for (const step of ["Qobuz", "Découvrir", "Meilleures ventes", name]) await card(page, step);
  await expect(page.locator(".browse-row").first()).toBeVisible();
}

/** Nothing of the element is cut off. */
const whole = (l: Locator) => l.evaluate((el) => el.scrollWidth <= el.clientWidth);

/** No sideways scroll, of the page nor of its content. */
async function noSidewaysScroll(page: Page) {
  const over = await page.evaluate(() => {
    const box = document.querySelector(".content")!;
    return Math.max(document.documentElement.scrollWidth - window.innerWidth, box.scrollWidth - box.clientWidth);
  });
  expect(over).toBeLessThanOrEqual(0);
}

test.beforeEach(async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
});

for (const width of [360, 390, 1280]) {
  test.describe(`at ${width} px`, () => {
    test.use({ viewport: { width, height: 780 } });

    test("an album shows the number and the title, not the artist of every track", async ({ page }) => {
      await page.goto("/");
      await openBestSeller(page, "Thriller");
      const row = page.locator(".browse-row").first();
      const title = row.locator(".row-title");
      await expect(title).toHaveText("1. Wanna Be Startin' Somethin'");
      expect(await whole(row.locator(".name"))).toBe(true);
      await expect(row.locator(".row-artist")).toHaveCount(0);
      await expect(row.locator(".meta")).toContainText("6:02");
      // the full name stays for a screen reader and on hover
      const full = "1. Michael Jackson — Wanna Be Startin' Somethin' (06:02)";
      await expect(row.locator(".name")).toHaveAttribute("title", full);
      await expect(row.locator(".name .sr-only")).toHaveText(full);
      await noSidewaysScroll(page);
    });

    test("a playlist of several artists shows each one", async ({ page }) => {
      await page.goto("/");
      await openBestSeller(page, "Grands voyages");
      const row = page.locator(".browse-row").nth(1);
      await expect(row.locator(".row-title")).toHaveText("2. Avalon");
      await expect(row.locator(".row-artist")).toHaveText("Rhiannon Giddens & Francesco Turrisi");
      await noSidewaysScroll(page);
    });

    test("opened directly, an album is named in the path, not numbered", async ({ page }) => {
      await page.goto("/");
      await card(page, "Dune (Live)"); // editorial rail of the home page
      const here = page.locator(".crumb .crumb-btn:disabled");
      await expect(here).toHaveText("Dune (Live) — Hans Zimmer");
      await expect(page.locator(".crumb .crumb-btn", { hasText: /^\s*album\s*$/ })).toHaveCount(0);
      await expect(here).toBeInViewport({ ratio: 1 });
      expect(await whole(here)).toBe(true);
      await page.reload();
      await card(page, "Dune (Live)");
      await expect(here).toHaveText("Dune (Live) — Hans Zimmer");
    });

    test("the card of a track shows its title too", async ({ page }) => {
      await page.goto("/");
      await openBestSeller(page, "Thriller");
      await page.locator('.seg-btn[title="Grille"]').click();
      const first = page.locator(".content .grid .card").first();
      await expect(first.locator(".t .row-title")).toHaveText("1. Wanna Be Startin' Somethin'");
      await expect(first.locator(".t")).toHaveAttribute("title", "1. Michael Jackson — Wanna Be Startin' Somethin' (06:02)");
      await noSidewaysScroll(page);
    });
  });
}

test("the files of an archive.org item keep their whole name", async ({ page }) => {
  await page.goto("/");
  await nav(page, "Parcourir");
  await card(page, "archive.org");
  await card(page, "KindOfBlue");
  await expect(page.locator(".content .grid .card .t").first()).toHaveText("01 - So What.flac");
});
