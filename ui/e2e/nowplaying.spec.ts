import { expect, test } from "@playwright/test";

// #169 — panneau « Lecture en cours » : sans pochette, le visuel par défaut est
// un dégradé accent + icône (classe .nocover), plus de grande surface sombre vide.

// #714: a Qobuz track as the server now records it (tags + link, no embedded art).
const QOBUZ_TRACK = {
  id: "q77", title: "Aerials", artist: "System of a Down", album: "Toxicity", album_artist: "System of a Down",
  duration_secs: 235, track_number: 14, disc_number: null, year: null, genre: null,
  uri: "src://mock-qobuz/track/77", source_id: "mock-qobuz", format: { kind: "pcm", sample_rate: 96000, bits: 24, channels: 2 },
  size_bytes: null, has_cover: false, external_url: "https://open.qobuz.com/track/77",
};

test.describe("Panneau Lecture en cours (#169)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("sans pochette, l'onglet Pochette affiche le dégradé .nocover", async ({ page }) => {
    // le mock joue tracks[0] (has_cover: false) : ouvrir le panneau via la pochette
    await page.locator("footer.player .cover").click();
    const panel = page.locator(".np-panel");
    await expect(panel).toHaveCount(1);
    // onglet Pochette actif par défaut
    await expect(panel.locator(".np-tab.active")).toHaveText("Pochette");
    const cover = panel.locator(".np-cover");
    await expect(cover).toHaveCount(1);
    await expect(cover).toHaveClass(/nocover/);
    await expect(cover.locator("img")).toHaveCount(0);
    // le dégradé accent est bien appliqué (background non uniforme)
    const bg = await cover.evaluate((el) => getComputedStyle(el).backgroundImage);
    expect(bg).toContain("gradient");
  });

  test("double-clic sur la pochette du panneau -> vue zen plein écran, Échap/clic/Entrée pour quitter (#214)", async ({ page }) => {
    await page.locator("footer.player .cover[role='button']").click();
    const cover = page.locator(".np-cover");
    await expect(cover).toBeVisible();
    await cover.dblclick();
    const zen = page.locator(".zen");
    await expect(zen).toBeVisible();
    await expect(zen).toHaveAttribute("role", "dialog");
    await expect(zen.locator(".zen-title")).toContainText("Morceau Un");
    await expect(zen.locator(".zen-seek input")).toBeVisible();
    // Échap quitte
    await page.keyboard.press("Escape");
    await expect(zen).toHaveCount(0);
    // clavier : Entrée sur la cover rouvre la vue zen, un clic la referme
    await cover.focus();
    await page.keyboard.press("Enter");
    await expect(zen).toBeVisible();
    await zen.click();
    await expect(zen).toHaveCount(0);
  });

  test("piste Qobuz : pochette de la source, nom de la source et lien externe (#714)", async ({ page }) => {
    await page.request.post("/api/__test/mock-sources", {
      data: { sources: [{ id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" }], health: {} },
    });
    await page.request.post("/api/player/play", { data: { queue: [QOBUZ_TRACK], index: 0 } });
    await page.goto("/");
    await expect(page.locator("footer.player .cover img")).toHaveAttribute("src", /\/api\/browse\/cover\?uri=src%3A%2F%2Fmock-qobuz/);
    await page.locator("footer.player .cover[role='button']").click();
    const panel = page.locator(".np-panel");
    await expect(panel.locator(".np-cover")).not.toHaveClass(/nocover/);
    await expect(panel.locator(".np-cover img")).toHaveCount(1);
    await panel.locator(".np-tab", { hasText: "Infos" }).click();
    await expect(panel.locator(".np-infos")).toContainText("Qobuz");
    await expect(panel.getByRole("link", { name: "Ouvrir sur le site de la source" })).toHaveAttribute("href", "https://open.qobuz.com/track/77");
  });
});
