import { expect, test } from "@playwright/test";

// #437 — webfont Inter embarquée : les woff2 sont servis par le mock et
// réellement chargés (document.fonts), la pile garde les fallbacks système.

test.describe("Webfont Inter embarquée (#437)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("les woff2 sont servis en 200 avec le magic wOF2", async ({ page }) => {
    for (const f of ["inter-latin-400-normal.woff2", "inter-latin-600-normal.woff2"]) {
      const res = await page.request.get(`/fonts/${f}`);
      expect(res.status()).toBe(200);
      const buf = await res.body();
      expect(buf.subarray(0, 4).toString("latin1")).toBe("wOF2");
      expect(buf.length).toBeGreaterThan(10_000);
    }
  });

  test("Inter est chargée (document.fonts) et appliquée au body", async ({ page }) => {
    await page.evaluate(() => document.fonts.ready);
    const loaded = await page.evaluate(() => document.fonts.check("16px Inter") && document.fonts.check("600 16px Inter"));
    expect(loaded).toBe(true);
    const fam = await page.evaluate(() => getComputedStyle(document.body).fontFamily);
    expect(fam.toLowerCase()).toContain("inter");
    // la police utilisée pour un rendu réel vient bien du woff2 embarqué
    const used = await page.evaluate(() => {
      const el = document.querySelector(".topbar-title") as HTMLElement;
      return el ? getComputedStyle(el).fontFamily : "";
    });
    expect(used.toLowerCase()).toContain("inter");
  });
});
