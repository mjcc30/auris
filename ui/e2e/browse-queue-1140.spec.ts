import { expect, test } from "@playwright/test";

// #1140: an item the server refuses leaves the queue as it was.

const SOURCES = [{ id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" }];

test("no playback entry of the menu empties the queue before the server answers", async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
  const queue = async () => (await (await page.request.get("/api/state")).json()).queue.map((t: { uri: string }) => t.uri);
  const before = await queue();
  expect(before.length).toBeGreaterThan(0);
  const asked: string[] = [];
  page.on("request", (r) => { if (r.method() === "POST") asked.push(new URL(r.url()).pathname); });
  await page.route("**/api/player/play", (route) =>
    route.fulfill({ status: 400, json: { error: "Aucun titre à lire dans ce dossier." } }));
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Parcourir" }).click();
  await page.locator(".content .card", { hasText: "Ma musique (PC)" }).click();
  await page.locator(".content .card", { hasText: "musique" }).first().locator(".card-menu").click();

  // one entry plays now: "play" replaces the queue by itself
  await expect(page.locator(".ctx-item", { hasText: "Vider la file" })).toHaveCount(0);
  await page.locator(".ctx-item", { hasText: "Lire maintenant" }).click();

  await expect(page.getByText("Aucun titre à lire dans ce dossier.")).toBeVisible();
  expect(asked).not.toContain("/api/queue/clear");
  expect(await queue()).toEqual(before);
});
