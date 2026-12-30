import { expect, test, type Page } from "@playwright/test";

// #1110: the page of a smart playlist converts it into a normal one, with the
// songs on display. The mock shows the songs of a smart playlist in reverse.

test.use({ serviceWorkers: "block" });

const titles = (page: Page) => page.locator(".content table.tracks .cell-name");
const convert = (page: Page) => page.getByRole("button", { name: "Convertir en liste normale" });
const smart = (page: Page) => page.locator(".content .badge", { hasText: "SMART" });
const REVERSED = ["Morceau Trois", "Morceau Deux", "Morceau Un"];

async function openPlaylist(page: Page) {
  await page.goto("/");
  const burger = page.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await page.locator(".nav-item", { hasText: "Listes de lecture" }).click();
  await page.locator(".content .card", { hasText: "Jazz" }).click();
  await expect(titles(page)).toHaveText(REVERSED);
}

test.beforeEach(async ({ page }) => {
  await page.request.post("/api/__test/reset");
  const rules = { match_all: true, rules: [{ field: "genre", op: "eq", value: "Jazz" }] };
  await page.request.post("/api/playlists", { data: { name: "Jazz", rules } });
});

test("converts after a confirmation, keeps the songs and their order", async ({ page }) => {
  await openPlaylist(page);
  let asked = "";
  page.once("dialog", (d) => { asked = d.message(); void d.accept(); });
  await convert(page).focus();
  await page.keyboard.press("Enter");

  await expect(smart(page)).toHaveCount(0);
  expect(asked).toContain("règles seront perdues définitivement");
  expect(asked).toContain("ne se mettra plus à jour");
  await expect(page.getByRole("button", { name: "Modifier les règles" })).toHaveCount(0);
  await expect(convert(page)).toHaveCount(0);
  await expect(titles(page)).toHaveText(REVERSED);

  // The songs can be moved now, and the server keeps their order.
  await page.locator(".content table.tracks tbody tr").first().getByTitle("Descendre").click();
  const moved = ["Morceau Deux", "Morceau Trois", "Morceau Un"];
  await expect(titles(page)).toHaveText(moved);

  await page.getByRole("button", { name: "Retour" }).click();
  await expect(page.locator(".content .card", { hasText: "Jazz" })).toContainText("3 titre(s)");
  await expect(smart(page)).toHaveCount(0);

  await page.reload();
  await page.locator(".nav-item", { hasText: "Listes de lecture" }).click();
  await page.locator(".content .card", { hasText: "Jazz" }).click();
  await expect(titles(page)).toHaveText(moved);
});

test("changes nothing when the confirmation is cancelled", async ({ page }) => {
  await openPlaylist(page);
  let patches = 0;
  page.on("request", (r) => { if (r.method() === "PATCH") patches++; });
  const asked = page.waitForEvent("dialog");
  const click = convert(page).click();
  await (await asked).dismiss();
  await click;
  await expect(smart(page)).toHaveCount(1);
  await expect(convert(page)).toBeVisible();
  expect(patches).toBe(0);
});

test("says a failed request and stays smart", async ({ page }) => {
  await openPlaylist(page);
  await page.route("**/api/playlists/*", (r) =>
    r.request().method() === "PATCH" ? r.fulfill({ status: 500, json: { error: "disk full" } }) : r.fallback());
  page.once("dialog", (d) => void d.accept());
  await convert(page).click();
  await expect(page.locator(".toast")).toContainText("disk full");
  await expect(smart(page)).toHaveCount(1);
  await expect(page.getByRole("button", { name: "Modifier les règles" })).toBeVisible();
  await expect(titles(page)).toHaveText(REVERSED);
});

test("the toolbar fits a 360 px screen and keeps its touch size", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 740 });
  await openPlaylist(page);
  const box = (await convert(page).boundingBox())!;
  expect(box.height).toBeGreaterThanOrEqual(44);
  for (const button of await page.locator(".content .toolbar .btn").all()) {
    const b = (await button.boundingBox())!;
    expect(b.x).toBeGreaterThanOrEqual(0);
    expect(b.x + b.width).toBeLessThanOrEqual(360);
  }
  expect(await page.locator("main.content").evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
});

test("the labels of the toolbar stay on one line beside the side menu", async ({ page }) => {
  await page.setViewportSize({ width: 1100, height: 800 });
  await openPlaylist(page);
  const cut = await page.locator(".content .toolbar .btn").evaluateAll((els) => els.filter((e) => e.scrollHeight > e.clientHeight).map((e) => e.textContent));
  expect(cut).toEqual([]);
});
