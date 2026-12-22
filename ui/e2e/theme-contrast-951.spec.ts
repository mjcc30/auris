import { expect, test } from "@playwright/test";

// #951: the page title is read on a sticky band painted over whatever scrolls
// under it. Measured on the computed colors, with every built-in theme.

// [theme, stylesheet of a pack]
const THEMES: [string, boolean][] = [
  ["dark", false], ["light", false],
  ["aurora", true], ["classipod", true], ["timon", true], ["timon-light", true],
];

test.describe("page title band (#951)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
  });
  test.afterAll(async ({ request }) => {
    await request.post("/api/__test/reset");
  });

  for (const [theme, isPack] of THEMES) {
    test(`title against its band >= 4.5:1 with the ${theme} theme`, async ({ page }) => {
      await page.request.put("/api/settings", { data: { appearance: { theme, accent: "#D4AF37", language: "fr", background: null } } });
      await page.goto("/");
      await page.waitForLoadState("networkidle");
      if (isPack) await page.waitForFunction(() => !!(document.getElementById("auris-theme-pack") as HTMLLinkElement | null)?.sheet);
      await expect(page.locator(".topbar-title")).toBeVisible();

      const ratio = await page.evaluate(() => {
        const context = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
        // a canvas reads any CSS color syntax, and composites the translucent band
        const paint = (...colors: string[]) => {
          for (const color of colors) {
            context.fillStyle = color;
            context.fillRect(0, 0, 1, 1);
          }
          const [r, g, b] = context.getImageData(0, 0, 1, 1).data;
          return [r, g, b].reduce((sum, c, i) => {
            const s = c / 255;
            return sum + [0.2126, 0.7152, 0.0722][i] * (s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4);
          }, 0);
        };
        const band = getComputedStyle(document.querySelector(".topbar")!).backgroundColor;
        const title = getComputedStyle(document.querySelector(".topbar-title")!).color;
        const text = paint(title);
        return Math.min(...["#000000", "#ffffff"].map((under) => {
          const ground = paint(under, band);
          return (Math.max(text, ground) + 0.05) / (Math.min(text, ground) + 0.05);
        }));
      });
      expect(ratio).toBeGreaterThanOrEqual(4.5);
    });
  }
});
