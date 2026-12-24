import { expect, test } from "@playwright/test";

// #1023: the page receives the queue only when it changes, and never shows an old one.
type Msg = { type: string; payload: { queue?: { title: string }[]; queue_rev?: number; shuffle?: boolean } };

const rows = (page: import("@playwright/test").Page) => page.locator("table.tracks tbody tr");

test.beforeEach(async ({ page }) => { await page.request.post("/api/__test/reset"); });

test("states come without the queue, which stays right when another device edits it", async ({ page }) => {
  const got: Msg[] = [];
  page.on("websocket", (ws) => ws.on("framereceived", (f) => { got.push(JSON.parse(String(f.payload))); }));
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "File d'attente" }).click();
  await expect(rows(page)).toHaveCount(3);

  const before = got.length;
  await page.request.post("/api/player/shuffle", { data: { enabled: true } });
  await expect.poll(() => got.length).toBeGreaterThan(before);
  expect(got.at(-1)!.payload.shuffle).toBe(true);
  expect(got.at(-1)!.payload.queue).toBeUndefined();
  await expect(rows(page)).toHaveCount(3);

  await page.request.post("/api/queue/move", { data: { from: 0, to: 2 } });
  await expect(rows(page).nth(2)).toContainText("Morceau Un");
  await expect(rows(page).nth(2)).toHaveClass(/playing/);
  expect(got.filter((m) => m.payload.queue)).toHaveLength(2);

  await page.reload();
  await page.locator(".nav-item", { hasText: "File d'attente" }).click();
  await expect(rows(page).nth(2)).toContainText("Morceau Un");
});

test("a lost message is made up for at once", async ({ page }) => {
  let lose = false;
  await page.routeWebSocket(/\/ws\?/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      if (lose && (JSON.parse(String(m)) as Msg).payload.queue) return; // the message with the new queue
      ws.send(m);
    });
  });
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "File d'attente" }).click();
  await expect(rows(page)).toHaveCount(3);
  lose = true;
  await page.request.delete("/api/queue/2");
  await page.request.post("/api/player/shuffle", { data: { enabled: true } }); // the next state names that queue
  await expect(rows(page)).toHaveCount(2, { timeout: 3000 }); // well before the read every 10 s
});

test("with an older server, whole states still work", async ({ page }) => {
  await page.routeWebSocket(/\/ws\?/, (ws) => {
    ws.connectToServer().onMessage(async () => {
      const payload = await (await page.request.get("/api/state")).json();
      ws.send(JSON.stringify({ type: "state", payload }));
    });
  });
  // drop what the older server does not know
  await page.route("**/api/state", (route) => {
    const headers = { ...route.request().headers() };
    delete headers["x-queue-rev"];
    return route.continue({ headers });
  });
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "File d'attente" }).click();
  await expect(rows(page)).toHaveCount(3);
  await page.request.delete("/api/queue/0");
  await expect(rows(page)).toHaveCount(2);
});
