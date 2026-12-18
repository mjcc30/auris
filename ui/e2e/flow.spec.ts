import { expect, test } from "@playwright/test";

// Flow (#120) : bouton « Flow » sur l'accueil → file infinie (≥ 20 titres) générée
// depuis favoris + historique, badge « FLOW » sur la file, un skip sur « next »
// est comptabilisé (pénalisation), arrêt manuel. Jamais de démarrage automatique.

test.describe("Flow (#120)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  test("clic Flow → file remplie (≥ 20 titres), badge FLOW, skip pénalisé, arrêt manuel", async ({ page }) => {
    await test.step("Given l'accueil, aucun Flow actif au départ", async () => {
      const st = await (await page.request.get("/api/flow")).json();
      expect(st.active).toBe(false);
    });

    await test.step("When je clique sur le bouton Flow de l'accueil", async () => {
      await page.locator(".toolbar button", { hasText: "Flow" }).first().click();
    });

    await test.step("Then la file est remplie d'au moins 20 titres et le Flow est actif", async () => {
      await expect.poll(async () => (await (await page.request.get("/api/flow")).json()).active).toBe(true);
      const flow = await (await page.request.get("/api/flow")).json();
      expect(flow.count).toBeGreaterThanOrEqual(20);
      const state = await (await page.request.get("/api/state")).json();
      expect(state.queue.length).toBeGreaterThanOrEqual(20);
      expect(state.status).toBe("playing");
    });

    await test.step("And le bouton Flow est actif sur l'accueil puis sur la file d'attente (même bouton, #788)", async () => {
      await expect(page.locator(".toolbar button", { hasText: "Flow" }).first()).toHaveAttribute("aria-pressed", "true");
      await page.locator(".nav-item", { hasText: "File d'attente" }).click();
      await expect(page.locator(".toolbar button[aria-pressed='true']", { hasText: "Flow" })).toHaveCount(1);
    });

    await test.step("When je skippe la piste en cours (next avant la fin)", async () => {
      await page.locator("button[title='Suivant']").click();
    });

    await test.step("Then le skip est comptabilisé dans les stats du Flow", async () => {
      await expect.poll(async () => (await (await page.request.get("/api/flow")).json()).total_skips).toBeGreaterThanOrEqual(1);
      const flow = await (await page.request.get("/api/flow")).json();
      expect(flow.top_skips.length).toBeGreaterThanOrEqual(1);
    });

    await test.step("And j'arrête le Flow en recliquant le bouton de la file d'attente", async () => {
      await page.locator(".toolbar button", { hasText: "Flow" }).click();
      await expect.poll(async () => (await (await page.request.get("/api/flow")).json()).active).toBe(false);
      await expect(page.locator(".toolbar button", { hasText: "Flow" })).toHaveAttribute("aria-pressed", "false");
    });

    await test.step("And le Flow se relance depuis la file d'attente (#788)", async () => {
      await page.locator(".toolbar button", { hasText: "Flow" }).click();
      await expect.poll(async () => (await (await page.request.get("/api/flow")).json()).active).toBe(true);
    });
  });
});
