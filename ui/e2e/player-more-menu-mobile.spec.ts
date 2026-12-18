import { expect, test, type Page } from "@playwright/test";

// #781 — menu « ⋯ » (et « Lire sur… ») du lecteur sur smartphone (Pixel 6 Pro) :
// il doit rester entièrement dans le viewport, en portrait comme en paysage, et
// ses entrées doivent recevoir le clic (rien ne les masque ni ne les rogne).

const VIEWPORTS = {
  portrait: { width: 412, height: 892 },
  paysage: { width: 892, height: 412 },
} as const;

async function measure(page: Page, menuSel: string) {
  return page.evaluate((sel) => {
    const menu = document.querySelector(sel) as HTMLElement;
    const r = menu.getBoundingClientRect();
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const items = Array.from(menu.querySelectorAll("button")) as HTMLElement[];
    // every control must be hit-tested to itself (not hidden/clipped by an ancestor),
    // once scrolled into view inside the menu
    const unreachable = items.filter((el) => {
      el.scrollIntoView({ block: "nearest" });
      const b = el.getBoundingClientRect();
      const hit = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2);
      return !hit || !el.contains(hit);
    }).length;
    const minItemHeight = Math.min(...items.map((el) => el.getBoundingClientRect().height));
    const m = menu.getBoundingClientRect();
    return {
      vw, vh, unreachable, minItemHeight,
      left: r.left, right: r.right, top: r.top, bottom: r.bottom,
      mTop: m.top, mBottom: m.bottom,
      overflowY: getComputedStyle(menu).overflowY,
      docOverflowX: document.documentElement.scrollWidth - vw,
    };
  }, menuSel);
}

for (const [name, vp] of Object.entries(VIEWPORTS)) {
  test.describe(`menus du lecteur — Pixel 6 Pro ${name} (#781)`, () => {
    test.use({ viewport: vp, deviceScaleFactor: 3.5, hasTouch: true, isMobile: true });

    test.beforeEach(async ({ page }) => {
      await page.request.post("/api/__test/reset");
      await page.goto("/");
    });

    for (const [label, sel, open] of [
      ["Options de lecture", ".more-menu", async (p: Page) => {
        await p.locator('footer.player button[aria-label^="Plus d\'options"]').tap();
      }],
      ["Lire sur…", ".output-menu", async (p: Page) => {
        await p.locator('footer.player button[aria-label^="Plus d\'options"]').tap();
        await p.locator(".more-item", { hasText: "Lire sur" }).tap();
      }],
    ] as const) {
      test(`${label} reste dans le viewport et ses entrées sont cliquables`, async ({ page }) => {
        await open(page);
        const menu = page.locator(sel);
        await expect(menu).toBeVisible();
        const m = await measure(page, sel);
        expect(m.left, JSON.stringify(m)).toBeGreaterThanOrEqual(0);
        expect(m.right, JSON.stringify(m)).toBeLessThanOrEqual(m.vw);
        expect(m.mTop, JSON.stringify(m)).toBeGreaterThanOrEqual(0);
        expect(m.mBottom, JSON.stringify(m)).toBeLessThanOrEqual(m.vh);
        expect(m.unreachable, JSON.stringify(m)).toBe(0);
        expect(m.minItemHeight, JSON.stringify(m)).toBeGreaterThanOrEqual(44);
        expect(m.overflowY, JSON.stringify(m)).toBe("auto");
        expect(m.docOverflowX).toBeLessThanOrEqual(1);
        if (sel === ".more-menu") {
          await expect(menu.locator(".more-device select")).toBeVisible();
        }
      });
    }

    test("« Lire sur… » s'ouvre depuis le menu ⋯ au toucher", async ({ page }) => {
      await page.locator('footer.player button[aria-label^="Plus d\'options"]').tap();
      await page.locator(".more-item", { hasText: "Lire sur" }).tap();
      await expect(page.locator(".output-menu")).toBeVisible();
      await expect(page.locator(".more-menu")).toHaveCount(0);
    });
  });
}
