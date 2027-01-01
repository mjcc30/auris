import { expect, test } from "@playwright/test";

// File d'attente (#432, façon Nova) : drag-handle, boutons ↑ ↓ × toujours
// visibles, piste courante surlignée, réordonnancement persistant via l'API.

test.describe("File d'attente — réordonnancement (#432)", () => {

  test.beforeEach(async ({ page }) => {

    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "File d'attente" }).click();
    await expect(page.locator("table.tracks tbody tr")).toHaveCount(3);
  });

  const rowTitle = (page: import("@playwright/test").Page, n: number) =>
    page.locator("table.tracks tbody tr").nth(n).locator("td").nth(2);

  test("drag-handle + boutons aria-label + piste courante surlignée", async ({ page }) => {

    const rows = page.locator("table.tracks tbody tr");
    await expect(rows.nth(0)).toHaveClass(/playing/);
    await expect(page.locator('tbody tr .grip[aria-label="Déplacer dans la file d\'attente"]')).toHaveCount(3);
    await expect(rows.nth(0).locator('button[aria-label="Monter dans la file d\'attente"]')).toBeDisabled();
    await expect(rows.nth(2).locator('button[aria-label="Descendre dans la file d\'attente"]')).toBeDisabled();
    await expect(rows.nth(1).locator('button[aria-label="Monter dans la file d\'attente"]')).toBeEnabled();
    await expect(rows.nth(1).locator('button[aria-label="Descendre dans la file d\'attente"]')).toBeEnabled();
    await expect(rows.nth(0).locator('button[aria-label="Retirer de la file d\'attente"]')).toBeEnabled();
  });

  test("« Descendre » réordonne la file, persistant côté API", async ({ page }) => {

    await expect(rowTitle(page, 0)).toContainText("Morceau Un");
    await page.locator("table.tracks tbody tr").nth(0)
      .locator('button[aria-label="Descendre dans la file d\'attente"]').click();
    // la mise à jour arrive par WebSocket (broadcast mock)
    await expect(rowTitle(page, 0)).toContainText("Morceau Deux");
    await expect(rowTitle(page, 1)).toContainText("Morceau Un");
    // persistance : GET /api/queue reflète le nouvel ordre
    const q = await (await page.request.get("/api/queue")).json();
    expect(q[0].title).toBe("Morceau Deux");
    expect(q[1].title).toBe("Morceau Un");
    // la piste courante (index 1) suit le déplacement
    const st = await (await page.request.get("/api/state")).json();
    expect(st.queue_index).toBe(1);
  });

  test("« Monter » remonte un titre", async ({ page }) => {

    await page.locator("table.tracks tbody tr").nth(2)
      .locator('button[aria-label="Monter dans la file d\'attente"]').click();
    await expect(rowTitle(page, 1)).toContainText("Morceau Trois");
    await expect(rowTitle(page, 2)).toContainText("Morceau Deux");
  });

  test("« Retirer » enlève la ligne", async ({ page }) => {

    await page.locator("table.tracks tbody tr").nth(0)
      .locator('button[aria-label="Retirer de la file d\'attente"]').click();
    await expect(page.locator("table.tracks tbody tr")).toHaveCount(2);
    await expect(rowTitle(page, 0)).toContainText("Morceau Deux");
  });
});

test.describe("in English (#1198)", () => {
  test.use({ serviceWorkers: "block" }); // the service worker answers before page.route

  test("the message of a saved queue is translated, its count too", async ({ page }) => {
    await page.route("**/api/packs/locale/en.json", (route) => route.fulfill({ path: "public/locales/en.json" }));
    await page.request.post("/api/__test/reset");
    await page.request.put("/api/settings", { data: { appearance: { theme: "dark", accent: "#D4AF37", language: "en", background: null } } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Queue" }).click();
    page.on("dialog", (dialog) => dialog.accept("Mix"));
    const save = page.locator("main.content .toolbar button", { hasText: "Enregistrer" });
    await save.click();
    await expect(page.locator(".toast")).toHaveText("Playlist “Mix” saved (3 tracks)");
    for (const left of [2, 1]) {
      await page.locator("table.tracks tbody tr").first().getByRole("button", { name: "Remove from the queue" }).click();
      await expect(page.locator("table.tracks tbody tr")).toHaveCount(left);
    }
    await save.click();
    await expect(page.locator(".toast")).toHaveText("Playlist “Mix” saved (1 track)");
  });
});
