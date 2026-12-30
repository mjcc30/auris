import { expect, type Page, test } from "@playwright/test";

// #955: on light grounds the status texts and the full-screen cover reach 4.5:1;
// the dark theme keeps its colours. Measured on the computed colours.

/** Status texts as the pages write them: [class, dark colour that must not change]. */
const STATUS: [string, string][] = [
  ["form-error", "rgb(255, 138, 138)"],
  ["pill warn", "rgb(235, 160, 30)"],
  ["upd-warn", "rgb(235, 160, 30)"],
  ["pill live", "rgb(255, 107, 107)"],
  ["pill down", "rgb(255, 107, 107)"],
  ["badge live", "rgb(255, 107, 107)"],
  ["badge ai", "rgb(196, 181, 253)"],
  ["rec-active", "rgb(255, 107, 100)"],
  ["ra-error", "rgb(255, 107, 107)"],
];

const setTheme = (page: Page, theme: string) =>
  page.request.put("/api/settings", { data: { appearance: { theme, accent: "#D4AF37", language: "fr", background: null } } });

async function open(page: Page, theme: string) {
  await setTheme(page, theme);
  await page.goto("/");
  await page.waitForLoadState("networkidle");
  // the Settings chunk brings remote-access.css
  await page.locator(".nav-item", { hasText: "Réglages" }).click();
  await page.locator(".set-group").first().waitFor();
  if (theme === "timon-light") await page.waitForFunction(() => !!(document.getElementById("auris-theme-pack") as HTMLLinkElement | null)?.sheet);
}

/** Contrast of each element of `selector`, its own tint composited over the grounds behind it. */
const contrasts = (page: Page, selector: string) =>
  page.locator(selector).evaluateAll((elements) => {
    const context = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
    return elements.map((el) => {
      const paint = (colors: string[]) => {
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
      const grounds: string[] = [];
      for (let e: Element | null = el; e; e = e.parentElement) grounds.unshift(getComputedStyle(e).backgroundColor);
      const ground = paint(["#ffffff", ...grounds]);
      const text = paint([getComputedStyle(el).color]);
      return {
        name: el.getAttribute("data-case") ?? el.className,
        color: getComputedStyle(el).color,
        ratio: (Math.max(text, ground) + 0.05) / (Math.min(text, ground) + 0.05),
      };
    });
  });

const addStatus = (page: Page) =>
  page.locator(".content").evaluate((main, classes) => {
    main.insertAdjacentHTML("afterbegin", ["--bg", "--surface", "--surface-high", "--row-hover"].map((ground) =>
      `<div style="background:var(${ground})">${classes.map((c) => `<span class="${c}" data-case="${c} on ${ground}">texte</span>`).join(" ")}</div>`,
    ).join(""));
  }, STATUS.map(([c]) => c));

test.describe("light theme contrast (#955)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
  });
  test.afterAll(async ({ request }) => {
    await request.post("/api/__test/reset");
  });

  for (const theme of ["light", "timon-light"]) {
    test(`status texts reach 4.5:1 with the ${theme} theme`, async ({ page }) => {
      await open(page, theme);
      await addStatus(page);
      for (const c of await contrasts(page, "[data-case]")) expect.soft(c.ratio, c.name).toBeGreaterThanOrEqual(4.5);
    });
  }

  test("the dark theme keeps its status colours", async ({ page }) => {
    await open(page, "dark");
    await addStatus(page);
    const seen = await contrasts(page, "[data-case$='--bg']");
    expect(seen.map((c) => c.color)).toEqual(STATUS.map(([, color]) => color));
  });

  for (const theme of ["light", "dark", "timon-light"]) {
    test(`the full-screen cover is readable with the ${theme} theme`, async ({ page }) => {
      await open(page, theme);
      await page.locator("footer.player .cover[role='button']").click();
      await page.locator(".np-cover[role='button']").dblclick();
      await expect(page.locator(".zen")).toBeVisible();
      const seen = await contrasts(page, ".zen-title, .zen-artist, .zen-album");
      expect(seen).toHaveLength(3);
      for (const c of seen) expect.soft(c.ratio, c.name).toBeGreaterThanOrEqual(4.5);
    });
  }
});
