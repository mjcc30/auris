// #1136: a reload never paints the default theme before the chosen one.
import { expect, test, type Page } from "@playwright/test";

const GOLD = "#d4af37";

// the service worker would answer in place of page.route
test.use({ serviceWorkers: "block" });

const theme = (page: Page, name: string) =>
  page.request.put("/api/settings", { data: { appearance: { theme: name, accent: "#D4AF37" } } });

const cssVar = (page: Page, name: string) =>
  page.evaluate((n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim(), name);

/** Holds an API answer back, as a slow server does. */
const slow = (page: Page, path: string, ms: number) =>
  page.route(`**${path}`, async (route) => {
    await new Promise((done) => setTimeout(done, ms));
    await route.continue();
  });

/** Notes the accent and the background of every frame, from the first one. */
const watchFrames = (page: Page) =>
  page.addInitScript(() => {
    const seen: string[] = ((window as unknown as { frames1136: string[] }).frames1136 = []);
    const note = () => {
      const css = document.documentElement && getComputedStyle(document.documentElement);
      const accent = css?.getPropertyValue("--accent").trim();
      if (accent) seen.push(`${accent} ${css.getPropertyValue("--bg").trim()}`);
      requestAnimationFrame(note);
    };
    requestAnimationFrame(note);
  });

const frames = (page: Page) =>
  page.evaluate(() => [...new Set((window as unknown as { frames1136: string[] }).frames1136)]);

/** Reloads with slow settings: every frame until they are applied must show the theme. */
async function reloadFrames(page: Page) {
  await watchFrames(page);
  await slow(page, "/api/settings", 500);
  const answered = page.waitForResponse("**/api/settings");
  await page.reload();
  await answered;
  await page.waitForLoadState("networkidle");
  return frames(page);
}

test.describe("first picture of a reload (#1136)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
  });
  test.afterAll(async ({ request }) => {
    await request.post("/api/__test/reset");
  });

  for (const [name, accent, bg] of [["aurora", "#7c5cff", "#0b1020"], ["light", "#7a5e14", "#f5f5f5"]]) {
    test(`${name}: the default accent is never painted`, async ({ page }) => {
      await theme(page, name);
      await page.goto("/");
      await expect.poll(() => cssVar(page, "--accent")).toBe(accent);
      await page.waitForLoadState("networkidle");
      expect(await reloadFrames(page)).toEqual([`${accent} ${bg}`]);
      await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute("content", bg);
    });
  }

  test("system theme: nothing fades in from the other mode", async ({ page }) => {
    await page.request.put("/api/settings", { data: { appearance: { theme: "system", accent: "#2f6fd0" } } });
    await page.goto("/");
    await page.waitForLoadState("networkidle");
    await page.addInitScript(() => {
      const fades: string[] = ((window as unknown as { fades1136: string[] }).fades1136 = []);
      document.addEventListener("transitionrun", (e) => {
        if (/color|background/.test(e.propertyName)) fades.push(`${(e.target as Element).className} ${e.propertyName}`);
      });
    });
    await slow(page, "/api/settings", 500);
    const answered = page.waitForResponse("**/api/settings");
    await page.reload();
    await answered;
    await page.waitForTimeout(500);
    expect(await page.evaluate(() => (window as unknown as { fades1136: string[] }).fades1136)).toEqual([]);
  });

  test("a first visit does not wait for the slow requests", async ({ page }) => {
    await theme(page, "light");
    await slow(page, "/api/library/stats", 8000);
    await page.goto("/");
    await expect(page.locator("html")).toHaveAttribute("data-theme", "light", { timeout: 4000 });
  });

  test("a theme changed on another device shows, and stays on the next reload", async ({ page }) => {
    await theme(page, "aurora");
    await page.goto("/");
    await expect.poll(() => cssVar(page, "--bg")).toBe("#0b1020");
    await page.waitForLoadState("networkidle");
    await theme(page, "classipod");
    await page.reload();
    await expect.poll(() => cssVar(page, "--bg")).toBe("#cfd3d9");
    await page.waitForLoadState("networkidle");
    expect(await reloadFrames(page)).toEqual(["#2f6fd0 #cfd3d9"]);
  });

  test("a removed theme falls back to the default one", async ({ page }) => {
    await theme(page, "aurora");
    await page.goto("/");
    await expect.poll(() => cssVar(page, "--accent")).toBe("#7c5cff");
    await page.waitForLoadState("networkidle");
    await page.route("**/api/packs/theme/aurora.css", (route) => route.fulfill({ status: 404, body: "gone" }));
    await page.reload();
    await expect(page.locator("style#auris-kept-theme")).toHaveCount(0);
    await expect.poll(async () => (await cssVar(page, "--accent")).toLowerCase()).toBe(GOLD);
    expect(await page.evaluate(() => localStorage.getItem("auris:appearance"))).toBeNull();
  });
});
