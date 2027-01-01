import { expect, type Page, test } from "@playwright/test";

// #1138: Deezer, Tidal and YouTube tracks have a picture; their folders have none.

const SOURCES = [{ id: "mock-deezer", name: "Deezer", enabled: true, kind: "deezer" }];

/** Opens the Deezer source, and returns the addresses of the pictures asked. */
async function openDeezer(page: Page) {
  const asked: string[] = [];
  page.on("request", (r) => {
    const url = new URL(r.url());
    if (url.pathname === "/api/browse/cover") asked.push(url.searchParams.get("uri")!);
  });
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Parcourir" }).click();
  await page.locator(".content .card", { hasText: "Deezer" }).click();
  await expect(page.locator(".content .card", { hasText: "Top titres" })).toBeVisible();
  return asked;
}

const openList = async (page: Page) => {
  await page.locator(".content .card", { hasText: "Top titres" }).click();
  await page.locator('.seg-btn[title="Liste"]').click();
  await expect(page.locator(".browse-row")).toHaveCount(100);
};

test.beforeEach(async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
});

test("a folder without a picture shows the icon and asks for nothing", async ({ page }) => {
  const asked = await openDeezer(page);
  await page.waitForTimeout(500);
  expect(asked).toEqual([]);
  await expect(page.locator(".content .card .cover img")).toHaveCount(0);
  await expect(page.locator(".content .card .cover svg").first()).toBeVisible();
});

test("the tracks of a list show their picture, asked as they come on screen", async ({ page }) => {
  const asked = await openDeezer(page);
  await openList(page);
  const img = page.locator(".browse-row").first().locator(".row-ico img");
  await expect.poll(() => img.evaluate((el: HTMLImageElement) => el.naturalWidth)).toBeGreaterThan(0);
  await page.waitForTimeout(500);
  expect(asked.length).toBeLessThan(60);
  await page.locator(".browse-row").last().scrollIntoViewIfNeeded();
  await expect.poll(() => asked.includes("src://mock-deezer/track/100")).toBe(true);
});

test("a track whose picture fails shows the icon", async ({ page }) => {
  await openDeezer(page);
  await openList(page);
  await expect(page.locator(".browse-row").nth(1).locator(".row-ico img")).toBeVisible();
  const third = page.locator(".browse-row").nth(2).locator(".row-ico"); // no picture in the mock
  await expect(third.locator("svg")).toBeVisible();
  await expect(third.locator("img")).toHaveCount(0);
});
