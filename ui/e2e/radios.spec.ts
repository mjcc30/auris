import { expect, test } from "@playwright/test";

// #469 — grille de tuiles Radios : densité, ratio 1:1, icône proportionnée
// centrée, et tooltip clampé dans la tuile (data-tip + bulle CSS, plus de
// `title` natif qui chevauche les tuiles voisines).

test.describe("Radios — grille de tuiles (#469)", () => {
  test.use({ viewport: { width: 1440, height: 900 } });

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Radios" }).click();
    await page.waitForSelector(".content .grid .card");
  });

  test("la grille est dense (>= 6 colonnes à 1440px) et chaque cover garde un ratio 1:1", async ({ page }) => {
    const grid = page.locator(".content .grid").first();
    const cols = await grid.evaluate((el) =>
      getComputedStyle(el).gridTemplateColumns.split(" ").filter(Boolean).length);
    expect(cols, "nombre de colonnes à 1440px").toBeGreaterThanOrEqual(6);

    const cards = page.locator(".content .grid .card");
    const n = await cards.count();
    expect(n, "tuiles de la racine Radios").toBeGreaterThanOrEqual(10);
    for (let i = 0; i < n; i++) {
      const ar = await cards.nth(i).locator(".cover").evaluate((el) => getComputedStyle(el).aspectRatio);
      expect(["1", "1 / 1"], `ratio du cover tuile ${i}`).toContain(ar);
    }
  });

  test("l'icône de chaque tuile est proportionnée (<= 40px) et centrée dans le cover", async ({ page }) => {
    const cards = page.locator(".content .grid .card");
    const n = await cards.count();
    for (let i = 0; i < n; i++) {
      const card = cards.nth(i);
      const cover = await card.locator(".cover").boundingBox();
      const ico = await card.locator(".cover svg").boundingBox();
      expect(ico, `icône présente tuile ${i}`).toBeTruthy();
      expect(ico!.width, `icône trop grande tuile ${i}`).toBeLessThanOrEqual(40);
      expect(Math.abs(ico!.x + ico!.width / 2 - (cover!.x + cover!.width / 2)), `icône non centrée en X tuile ${i}`).toBeLessThanOrEqual(4);
      expect(Math.abs(ico!.y + ico!.height / 2 - (cover!.y + cover!.height / 2)), `icône non centrée en Y tuile ${i}`).toBeLessThanOrEqual(4);
    }
  });

  test("la tuile a un data-tip complet, pas de title natif, et la bulle est clampée à la tuile au survol", async ({ page }) => {
    const card = page.locator(".content .grid .card").first();
    const tEl = card.locator(".t");
    const label = (await tEl.textContent())!.trim();
    expect(await tEl.getAttribute("title"), "plus de tooltip natif qui déborde").toBeNull();
    await expect(card).toHaveAttribute("data-tip", label);

    await card.hover();
    const after = await card.evaluate((el) => {
      const cs = getComputedStyle(el, "::after");
      const t = el.querySelector(".t") as HTMLElement;
      return { content: cs.content, left: cs.left, right: cs.right, maxWidth: cs.maxWidth, tWidth: t.getBoundingClientRect().width };
    });
    expect(after.content, "bulle ::after avec le nom complet").toContain(label);
    // clamp : ancrée à 8px dans la carte et max-width 100% -> jamais plus large que la tuile
    expect(after.left === "8px" && after.right === "8px" && /100%/.test(after.maxWidth),
      `bulle clampée à la largeur de la tuile (left=${after.left} right=${after.right} maxWidth=${after.maxWidth}, tuile=${after.tWidth}px)`).toBe(true);
  });
});
