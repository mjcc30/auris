import { expect, type Page, test } from "@playwright/test";

// #905: with reduced motion asked, no animation loops. The dots stay at full
// opacity; a bar of unknown progress stands still, striped, never a share done.

/** Opacity of an element (or its ::before dot) over about one blink, and what still runs. */
const sample = (page: Page, selector: string, pseudo?: string) =>
  page.locator(selector).first().evaluate(async (el, pseudo) => {
    const opacities: string[] = [];
    for (let i = 0; i < 12; i++) {
      opacities.push(getComputedStyle(el, pseudo).opacity);
      await new Promise((r) => setTimeout(r, 110));
    }
    return { opacities: [...new Set(opacities)], running: document.getAnimations().filter((a) => a.playState === "running").length };
  }, pseudo ?? null);

test.describe("reduced motion (#905)", () => {
  test.beforeEach(async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });
  test.afterAll(async ({ request }) => {
    await request.post("/api/__test/reset");
  });

  test("the LIVE and record dots stand still at full opacity", async ({ page }) => {
    await page.request.post("/api/__test/live");
    await expect(page.locator("footer.player .badge.live")).toBeVisible();
    expect(await sample(page, "footer.player .badge.live", "::before")).toEqual({ opacities: ["1"], running: 0 });

    await page.locator('footer.player button[title^="Enregistrer la radio"]').click();
    await expect(page.locator(".rec-dot")).toBeVisible();
    expect(await sample(page, ".rec-dot")).toEqual({ opacities: ["1"], running: 0 });
  });

  test("a bar of unknown progress is a full striped bar, still", async ({ page }) => {
    // the two bars as the pages draw them, with the inline width of the scan bar
    await page.locator(".content").evaluate((main) => {
      main.insertAdjacentHTML("afterbegin",
        '<div class="scan-progress-track" style="width:300px"><div class="fill indeterminate" style="width:100%"></div></div>' +
        '<div class="upd-progress" style="width:300px"><span></span></div>');
    });
    await page.waitForTimeout(200); // the one 0.01 ms run is over after a frame
    for (const bar of [".scan-progress-track .fill.indeterminate", ".upd-progress span"]) {
      const seen = await page.locator(bar).evaluate((el) => ({
        width: el.getBoundingClientRect().width,
        left: el.getBoundingClientRect().left - el.parentElement!.getBoundingClientRect().left,
        image: getComputedStyle(el).backgroundImage,
        running: el.getAnimations().filter((a) => a.playState === "running").length,
      }));
      expect(seen.width, bar).toBeCloseTo(300, 0);
      expect(seen.left, bar).toBeCloseTo(0, 0);
      expect(seen.image, bar).toContain("repeating-linear-gradient");
      expect(seen.running, bar).toBe(0);
    }
  });

  test("the spinner of a lost connection stays on screen, still", async ({ page }) => {
    await page.locator(".content").evaluate((main) => main.insertAdjacentHTML("afterbegin", '<div class="conn-lost-spin"></div>'));
    const spin = page.locator(".content .conn-lost-spin");
    await expect(spin).toBeVisible();
    await page.waitForTimeout(200);
    expect(await spin.evaluate((el) => el.getAnimations().filter((a) => a.playState === "running").length)).toBe(0);
  });

  test("without the preference the dot still blinks", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "no-preference" });
    await page.request.post("/api/__test/live");
    await expect(page.locator("footer.player .badge.live")).toBeVisible();
    expect((await sample(page, "footer.player .badge.live", "::before")).opacities.length).toBeGreaterThan(1);
  });
});
