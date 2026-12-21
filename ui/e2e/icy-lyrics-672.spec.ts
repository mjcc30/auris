import { expect, test } from "@playwright/test";

// #672 — a live stream with an ICY title ("Artist — Title"): the Now playing
// panel shows the parsed artist and title, the Lyrics tab comes back while the
// title is known, and "Search in Auris" opens Search with "artist title".

test.describe("ICY title of a live stream (#672)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/live", { data: { position_secs: 30 } });
    await page.goto("/");
  });

  test("shows artist and title, lyrics and the Search in Auris action", async ({ page }) => {
    await page.locator("footer.player .cover").click();
    const panel = page.locator(".np-panel");
    await expect(panel.locator(".np-icy-title")).toHaveText("Morceau Live");
    await expect(panel.locator(".np-icy-artist")).toHaveText("Artiste Live");

    await panel.locator(".np-tab", { hasText: "Paroles" }).click();
    await expect(panel.locator(".np-lyrics .line").first()).toHaveText("Première ligne");
    await expect(panel.locator(".np-src")).toContainText("lrclib.net");
    // the position counts from the connection, not from the track start
    await expect(panel.locator(".np-lyrics .line.active")).toHaveCount(0);

    await panel.locator(".np-tab", { hasText: "Radio" }).click();
    await panel.getByRole("button", { name: "Rechercher dans Auris" }).click();
    await expect(page.locator(".topbar-title")).toHaveText("Recherche");
    await expect(page.locator("input[type=text]").first()).toHaveValue("Artiste Live Morceau Live");
  });

  test("follows the title: new lyrics lookup, then no tab without a track", async ({ page }) => {
    await page.locator("footer.player .cover").click();
    const panel = page.locator(".np-panel");
    await panel.locator(".np-tab", { hasText: "Paroles" }).click();
    await expect(panel.locator(".np-lyrics .line").first()).toHaveText("Première ligne");

    const lookup = page.waitForRequest((r) => r.url().includes("/api/lyrics/lookup") && r.url().includes("Autre"));
    await page.request.post("/api/__test/live", {
      data: { stream_title: "Autre - Suivant", stream_track: { artist: "Autre", title: "Suivant" } },
    });
    await lookup;
    await expect(panel.locator(".np-lyrics")).toContainText("Paroles introuvables pour ce titre.");

    await page.request.post("/api/__test/live", { data: { stream_title: "Radio Test", stream_track: null } });
    await expect(panel.locator(".np-tab", { hasText: "Paroles" })).toHaveCount(0);
    await expect(panel.locator(".np-icy")).toHaveCount(0);
    await expect(panel.locator(".np-badges")).toContainText("Radio Test");
  });
});
