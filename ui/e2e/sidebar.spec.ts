import { expect, test } from "@playwright/test";

// #320 — la sidebar ne doit pas être coupée : la zone de navigation scrolle
// dans son propre conteneur, le footer (.sysinfo : compteurs + build) reste
// épinglé et visible dans le viewport sans scroll.

test.describe("Sidebar — footer épinglé (#320)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    const many = Array.from({ length: 10 }, (_, i) => ({
      id: `s${i}`,
      name: `Source ${i} — musique`,
      enabled: true,
      kind: "smb",
      host: `10.0.0.${i}`,
    }));
    await page.request.post("/api/__test/mock-sources", { data: { sources: many, health: {} } });
    await page.goto("/");
  });

  test("avec 10 sources, le footer (compteurs + build) tient dans le viewport", async ({ page }) => {
    const sysinfo = page.locator(".sysinfo");
    await expect(sysinfo).toBeVisible();
    await expect(sysinfo).toContainText("v0.9.0");
    // compteurs bibliothèque visibles (pistes/albums/artistes)
    await expect(sysinfo.locator(".stats")).toContainText(/titres?/);
    const box = await sysinfo.boundingBox();
    const vh = page.viewportSize()!.height;
    expect(box).not.toBeNull();
    expect(box!.y).toBeGreaterThanOrEqual(0);
    expect(box!.y + box!.height).toBeLessThanOrEqual(vh);
  });

  test("la nav scrolle dans .sidebar-scroll, la sidebar elle-même ne scrolle plus", async ({ page }) => {
    const sidebar = page.locator(".sidebar");
    const scroll = page.locator(".sidebar-scroll");
    await expect(scroll).toBeAttached();
    const info = await sidebar.evaluate((el) => {
      const cs = getComputedStyle(el);
      const sc = el.querySelector(".sidebar-scroll") as HTMLElement;
      const scs = getComputedStyle(sc);
      return {
        sidebarOverflowY: cs.overflowY,
        scrollOverflowY: scs.overflowY,
        scrollOverflows: sc.scrollHeight > sc.clientHeight,
      };
    });
    expect(info.sidebarOverflowY).toBe("hidden");
    expect(["auto", "scroll"]).toContain(info.scrollOverflowY);
    expect(info.scrollOverflows).toBe(true);
  });
});
