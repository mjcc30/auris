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
    // --accent par défaut #D4AF37 (or premium) -> rgb(212, 175, 55) ; selon plateforme
    // Chromium sérialise en rgb(...) ou color(srgb 0.831373 0.686275 0.215686 / 0.55)
    const parts = [0xd4, 0xaf, 0x37];
    const rgb = parts.join(", ");
    const exp = parts.map((v) => v / 255);
    const srgb = exp.map((v) => v.toFixed(6)).join(" ");
    const m = info.scrollbarColor.match(/srgb ([\d.]+) ([\d.]+) ([\d.]+)/);
    expect(m).toBeTruthy();
    m!.slice(1).forEach((v, i) => expect(Math.abs(Number(v) - exp[i])).toBeLessThan(1e-6));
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
