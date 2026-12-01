import { expect, test } from "@playwright/test";

// #207 — barre de scroll fine, aux couleurs du thème : `scrollbar-width: thin`
// + thumb/pouce en var(--accent) (au lieu du gris fixe #3a3a3a), et la couleur
// suit le thème actif (classipod = accent bleu #2f6fd0).

test.describe("Scrollbar (#207)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("scrollbar fine et colorée avec l'accent du thème par défaut", async ({ page }) => {
    const info = await page.evaluate(() => {
      const cs = getComputedStyle(document.documentElement);
      const thumb = getComputedStyle(document.body, "::-webkit-scrollbar-thumb");
      return { scrollbarWidth: cs.scrollbarWidth, scrollbarColor: cs.scrollbarColor, thumbBg: thumb.backgroundColor };
    });
    expect(info.scrollbarWidth).toBe("thin");
    // --accent par défaut #1ed760 -> rgb(30, 215, 96) ; selon plateforme Chromium
    // sérialise en rgb(...) ou color(srgb 0.117647 0.843137 0.376471 / 0.55)
    const rgb = "30, 215, 96";
    const srgb = "0.117647 0.843137 0.376471";
    expect(info.scrollbarColor).toContain(srgb);
    expect([`rgb(${rgb})`, `color(srgb ${srgb}`].some((f) => info.thumbBg.includes(f) || info.thumbBg.includes(rgb))).toBe(true);
  });

  test("la couleur de la scrollbar suit l'accent du thème classipod", async ({ page }) => {
    await page.request.put("/api/settings", {
      data: { appearance: { theme: "classipod", accent: "#2f6fd0", language: "fr", background: null } },
    });
    await page.reload();
    await page.waitForLoadState("networkidle");
    const color = await page.evaluate(() => getComputedStyle(document.documentElement).scrollbarColor);
    // --accent classipod #2f6fd0 -> color(srgb 0.184314 0.435294 0.815686 / 0.55)
    expect(color).toContain("0.184314 0.435294 0.815686");
  });
});
