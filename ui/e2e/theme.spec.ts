import { expect, test } from "@playwright/test";

// Thème « Classipod » (#118) : pack servi par /api/packs, appliqué via une
// balise <link id="auris-theme-pack">, Cover Flow visible sur l'accueil.

test.describe("thème Classipod", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("le pack classipod est listé par /api/packs", async ({ page }) => {
    const res = await page.request.get("/api/packs");
    const packs = await res.json();
    const theme = packs.themes.find((x: { id: string }) => x.id === "classipod");
    expect(theme).toBeTruthy();
    expect(theme.builtin).toBe(true);
  });

  // #933: a theme left by a test must not reach the next spec
  test("the mock reset restores the default appearance", async ({ page }) => {
    await page.request.put("/api/settings", { data: { appearance: { theme: "classipod", accent: "#2f6fd0" } } });
    await page.request.post("/api/__test/reset");
    const settings = await (await page.request.get("/api/settings")).json();
    expect(settings.appearance).toMatchObject({ theme: "dark", accent: "#D4AF37" });
  });

  test("sélectionner le thème applique la feuille de pack et le Cover Flow sur l'accueil", async ({ page }) => {
    await test.step("Given le réglage apparence en thème sombre", async () => {
      // without this wait the count below passes before the settings are applied
      await page.waitForLoadState("networkidle");
      await expect(page.locator("link#auris-theme-pack")).toHaveCount(0);
    });

    await test.step("When j'active le thème classipod via l'API réglages", async () => {
      await page.request.put("/api/settings", {
        data: { appearance: { theme: "classipod", accent: "#2f6fd0", language: "fr", background: null } },
      });
      await page.reload();
      await page.waitForLoadState("networkidle");
    });

    await test.step("Then la feuille du pack est chargée", async () => {
      const link = page.locator("link#auris-theme-pack");
      await expect(link).toHaveCount(1);
      await expect(link).toHaveAttribute("href", /\/api\/packs\/theme\/classipod\.css$/);
    });

    await test.step("And le Cover Flow de l'accueil est rendu avec les albums du mock", async () => {
      const flow = page.locator(".coverflow");
      await expect(flow).toHaveCount(1);
      await expect(page.locator(".cf-item")).toHaveCount(3);
      await expect(page.locator(".cf-item.center .cf-title")).toContainText("Album Alpha");
    });

    await test.step("When je fais défiler le carrousel à la molette", async () => {
      await page.locator(".coverflow").hover();
      await page.mouse.wheel(0, 240);
      await expect(page.locator(".cf-item.center .cf-title")).toContainText("Album Beta");
    });
  });
});
