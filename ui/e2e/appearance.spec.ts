import { expect, test } from "@playwright/test";

// #435 — Apparence en cartes à aperçu façon Nova : mode Clair/Sombre/Système
// en cartes, packs (aurora/classipod) en cartes avec aperçu coloré depuis le
// CSS du pack, arrière-plan « Pochette (glow) » dynamique.

async function openSettings(p: import("@playwright/test").Page) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Réglages" }).click();
  await expect(p.locator(".topbar-title")).toContainText("Réglages");
}

async function openApparence(p: import("@playwright/test").Page) {
  await openSettings(p);
  const group = p.locator(".set-group", { hasText: "Apparence" });
  await group.locator(".set-group-head").click();
  await expect(group).toHaveClass(/open/);
}

async function appearance(page: import("@playwright/test").Page) {
  const s = await page.request.get("/api/settings").then((r) => r.json());
  return s.appearance as { theme: string; background: string | null };
}

test.describe("Apparence en cartes à aperçu (#435)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("cartes mode (Clair/Sombre/Système) + packs, sélection persistée via API", async ({ page }) => {
    await openApparence(page);

    const themeRow = page.locator(".set-row", { has: page.locator(".set-label", { hasText: /^Thème$/ }) });
    const cards = themeRow.locator(".app-card");
    // 3 modes intégrés + aurora, classipod, timon, timon-light (mock)
    await expect(cards).toHaveCount(7);
    // la carte active a la bordure accent
    await expect(cards.filter({ hasText: "Sombre" })).toHaveClass(/active/);

    await cards.filter({ hasText: "Clair" }).click();
    await expect(await appearance(page)).toMatchObject({ theme: "light" });
    await expect(cards.filter({ hasText: "Clair" })).toHaveClass(/active/);

    // pack aurora : aperçu coloré depuis le CSS du pack (--bg #0b1020)
    await cards.filter({ hasText: "aurora" }).click();
    await expect(await appearance(page)).toMatchObject({ theme: "aurora" });
    const pvMain = cards.filter({ hasText: "aurora" }).locator(".pv-main");
    expect(await pvMain.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe("rgb(11, 16, 32)");
  });

  // #911 — the packs bring their own accent while the saved one is the default gold.
  for (const pack of [
    { id: "timon", bg: "rgb(26, 23, 31)", surface: "rgb(34, 30, 39)", accent: "rgb(249, 187, 145)" },
    { id: "timon-light", bg: "rgb(243, 238, 232)", surface: "rgb(251, 249, 247)", accent: "rgb(180, 104, 63)" },
  ]) {
    test(`${pack.id}: own preview, own accent over the default gold, chosen accent wins, back to gold`, async ({ page }) => {
      const root = () => page.evaluate(() => {
        const probe = document.body.appendChild(document.createElement("i"));
        probe.style.color = "var(--accent)";
        const colors = [getComputedStyle(document.body).backgroundColor, getComputedStyle(probe).color];
        probe.remove();
        return colors;
      });
      const GOLD = ["rgb(18, 18, 18)", "rgb(212, 175, 55)"];
      await openApparence(page);
      await expect.poll(root).toEqual(GOLD);

      const card = page.locator(".app-card").filter({ has: page.getByText(pack.id, { exact: true }) });
      const color = (sel: string) => card.locator(sel).evaluate((el) => getComputedStyle(el).backgroundColor);
      await expect.poll(() => color(".pv-main")).toBe(pack.bg);
      expect(await color(".pv-rail")).toBe(pack.surface);
      expect(await color(".pv-block >> nth=0")).toBe(pack.accent);

      await card.click();
      await expect(card).toHaveClass(/active/);
      await expect.poll(root).toEqual([pack.bg, pack.accent]);
      expect(await appearance(page)).toMatchObject({ theme: pack.id, accent: "#D4AF37" });
      await page.reload();
      await expect.poll(root).toEqual([pack.bg, pack.accent]);

      await openApparence(page);
      await page.locator('.swatch[title="#aa00ff"]').click();
      await expect.poll(root).toEqual([pack.bg, "rgb(170, 0, 255)"]);
      await page.locator('.swatch[title="#d4af37"]').click();
      await expect.poll(root).toEqual([pack.bg, pack.accent]);
      await page.locator(".app-card", { hasText: "Sombre" }).click();
      await expect.poll(root).toEqual(GOLD);
    });
  }

  // #911 — a community pack may declare only part of the accent set.
  test.describe("partial pack", () => {
    test.use({ serviceWorkers: "block" }); // its fetches would bypass page.route
    for (const [name, css, expected] of [
      ["#rgb accent only", ":root { --accent: #06c; }", ["#0066cc", "#0052b8", "#0066cc", "#ffffff"]],
      ["accent and ink only", ":root { --accent: #1e40af; --accent-ink: #93c5fd; }", ["#1e40af", "#0a2c9b", "#93c5fd", "#ffffff"]],
    ] as const) {
      test(`${name}: readable buttons, no gold hover`, async ({ page }) => {
        await page.route("**/api/packs/theme/timon.css", (r) => r.fulfill({ contentType: "text/css", body: css }));
        await page.request.put("/api/settings", { data: { appearance: { theme: "timon", accent: "#D4AF37" } } });
        await page.reload();
        await expect.poll(() => page.evaluate(() => {
          const style = getComputedStyle(document.documentElement);
          return ["--accent", "--accent-dark", "--accent-ink", "--on-accent"].map((v) => style.getPropertyValue(v).trim());
        })).toEqual(expected);
      });
    }
  });

  test("arrière-plan « Pochette (glow) » : persisté 'cover' + .bg-glow sur la pochette courante", async ({ page }) => {
    await openApparence(page);

    const bgRow = page.locator(".set-row", { has: page.locator(".set-label", { hasText: /^Arrière-plan$/ }) });
    const cards = bgRow.locator(".app-card");
    await expect(cards).toHaveCount(3); // Aucun / Pochette (glow) / Image personnalisée
    await expect(cards.filter({ hasText: "Aucun" })).toHaveClass(/active/);

    await cards.filter({ hasText: "Pochette" }).click();
    await expect(await appearance(page)).toMatchObject({ background: "cover" });

    // glow dynamique rendu derrière l'interface, sur la pochette du morceau courant
    const glow = page.locator(".bg-glow");
    await expect(glow).toBeVisible();
    const img = await glow.evaluate((el) => getComputedStyle(el).backgroundImage);
    expect(img).toContain("/api/library/cover/");

    await cards.filter({ hasText: "Aucun" }).click();
    await expect(await appearance(page)).toMatchObject({ background: null });
    await expect(glow).toHaveCount(0);
  });

  test("mobile 412px : la grille de cartes passe sur au moins 2 colonnes", async ({ page }) => {
    await page.setViewportSize({ width: 412, height: 800 });
    await openApparence(page);
    const themeRow = page.locator(".set-row", { has: page.locator(".set-label", { hasText: /^Thème$/ }) });
    const grid = themeRow.locator(".app-cards");
    const cols = await grid.evaluate((el) => getComputedStyle(el).gridTemplateColumns.split(" ").length);
    expect(cols).toBeGreaterThanOrEqual(2);

    await themeRow.locator(".app-card", { hasText: "Système" }).click();
    await expect(await appearance(page)).toMatchObject({ theme: "system" });
  });
});
