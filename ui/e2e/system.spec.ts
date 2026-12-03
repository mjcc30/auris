import { expect, test } from "@playwright/test";

// #192 — tampon de build : la sidebar affiche version + commit git du binaire,
// pour qu'une capture d'écran dise toujours quel build exact tourne.

test.describe("Tampon de build (#192)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("la sidebar affiche « v<version> · <commit> » issu de /api/system/info", async ({ page }) => {
    const sysinfo = page.locator(".sysinfo");
    await expect(sysinfo).toContainText("v0.9.0");
    await expect(sysinfo).toContainText("v0.8.0-12-g970d363");
    // le title (hover) porte le détail complet du build
    await expect(sysinfo).toHaveAttribute("title", /compilé le 2026-11-30 21:00 UTC/);
  });

  test("à étroit viewport, le badge version est tronqué en ellipsis + tooltip complet (#244)", async ({ page }) => {
    await page.setViewportSize({ width: 200, height: 800 });
    const ver = page.locator(".sysinfo .ver");
    await expect(ver).toBeAttached();
    const info = await ver.evaluate((el) => {
      const cs = getComputedStyle(el);
      return { whiteSpace: cs.whiteSpace, overflow: cs.overflow, textOverflow: cs.textOverflow, scrollWidth: el.scrollWidth, clientWidth: el.clientWidth };
    });
    expect(info.whiteSpace).toBe("nowrap");
    expect(info.overflow).toBe("hidden");
    expect(info.textOverflow).toBe("ellipsis");
    // le texte déborde réellement -> tronqué, pas coupé en pleine lettre
    expect(info.scrollWidth).toBeGreaterThan(info.clientWidth);
    // le tooltip porte la version + le commit complets
    await expect(page.locator(".sysinfo")).toHaveAttribute("title", /v0\.9\.0 — build v0\.8\.0-12-g970d363/);
  });
});
