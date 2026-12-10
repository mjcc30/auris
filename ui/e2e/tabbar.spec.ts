import { expect, test } from "@playwright/test";

// #428 — bottom tab bar façon Nova : visible sous 880px, absente au-delà.

test.describe("Bottom tab bar (#428)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("à 412px la barre est rendue : 5 onglets, actif en aria-current, navigation fonctionnelle", async ({ page }) => {
    await page.setViewportSize({ width: 412, height: 915 });
    const bar = page.locator(".tabbar");
    await expect(bar).toBeVisible();
    await expect(bar.locator(".tab-item")).toHaveCount(5);
    await expect(bar.locator('.tab-item[aria-current="page"]')).toHaveCount(1);
    await expect(bar.locator(".tab-item.active")).toContainText("Accueil");

    await bar.locator(".tab-item", { hasText: "Parcourir" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Parcourir");
    await expect(bar.locator(".tab-item", { hasText: "Parcourir" })).toHaveAttribute("aria-current", "page");
    await expect(bar.locator(".tab-item.active")).toContainText("Parcourir");
  });

  test("à 1440px la barre est absente (le rail desktop suffit)", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await expect(page.locator(".tabbar")).toBeHidden();
    await expect(page.locator(".sidebar")).toBeVisible();
  });

  test("à 880px pile la barre disparaît (breakpoint retenu, documenté)", async ({ page }) => {
    await page.setViewportSize({ width: 880, height: 900 });
    await expect(page.locator(".tabbar")).toBeHidden();
  });
});
