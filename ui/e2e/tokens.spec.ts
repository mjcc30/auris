import { expect, test } from "@playwright/test";

// #433 — régression des tailles en style calculé (navigateur réel) :
// cartes 16px, pochettes insérées façon Nova (#477, radius 8px, padding carte 8px),
// icon-btn 44px, .btn min-height 56px en < 880px.

test.describe("design tokens #433 (computed style)", () => {

  test.beforeEach(async ({ page }) => {

    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("desktop 1100px : carte 16px, pochette insérée façon Nova (#477), icon-btn 44px", async ({ page }) => {

    await page.setViewportSize({ width: 1100, height: 800 });
    await page.reload();
    const card = page.locator(".card:not(.src-tile):not(.qa-add):not(.round)").filter({ has: page.locator(".cover .fav-heart") }).first();
    await expect(card).toBeVisible();
    expect(await card.evaluate((el) => getComputedStyle(el).borderTopLeftRadius)).toBe("16px");
    const cover = card.locator(".cover").first();
    // #477 : pochette insérée dans la card (radius 8px propre), padding carte 8px de chaque côté
    expect(await cover.evaluate((el) => getComputedStyle(el).borderTopLeftRadius)).toBe("8px");
    const cardW = await card.evaluate((el) => el.clientWidth); // inclut le padding (pas la bordure)
    const coverW = await cover.evaluate((el) => el.clientWidth);
    expect(coverW).toBe(cardW - 16);
    // #477 : tuile transparente au repos (façon Nova)
    await expect(card).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
    // #477 : cœur caché au repos, révélé au survol. #520 : plus de bouton
    // lecture en surimpression — le ::after de la cover est supprimé (la carte
    // entière est le clic), donc content: none au repos comme au survol.
    const heart = cover.locator(".fav-heart").first();
    await expect(heart).toHaveCSS("opacity", "0");
    expect(await cover.evaluate((el) => getComputedStyle(el, "::after").content)).toBe("none");
    await card.hover();
    await expect(heart).toHaveCSS("opacity", "1");
    expect(await cover.evaluate((el) => getComputedStyle(el, "::after").content)).toBe("none");
    const iconBtn = page.locator("table.tracks .q-actions .icon-btn").first();
    await page.locator(".nav-item", { hasText: "File d'attente" }).click();
    await expect(iconBtn).toBeVisible();
    expect(await iconBtn.evaluate((el) => getComputedStyle(el).width)).toBe("44px");
  });

  test("mobile 412px (Pixel 6 Pro) : .btn min-height 56px, tabbar 48px", async ({ page }) => {

    await page.setViewportSize({ width: 412, height: 915 });
    await page.evaluate(() => {
      const items = Array.from(document.querySelectorAll(".nav-item")) as HTMLElement[];
      const it = items.find((el) => el.textContent && el.textContent.trim().startsWith("Réglages"));
      if (it) it.click();
    });
    await page.waitForTimeout(400);
    const btn = page.locator(".btn").first();
    await expect(btn).toBeVisible();
    expect(await btn.evaluate((el) => getComputedStyle(el).minHeight)).toBe("56px");
    const tab = page.locator(".tab-item").first();
    await expect(tab).toBeVisible();
    const h = await tab.evaluate((el) => getComputedStyle(el).minHeight);
    expect(h).toBe("48px");
  });
});
