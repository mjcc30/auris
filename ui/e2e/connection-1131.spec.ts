import { expect, test, type Page } from "@playwright/test";

// #1131: a short network cut is repaired without the "Connection lost" window and
// without a reload; the page is reloaded only for another version of the server.

test.use({ viewport: { width: 390, height: 844 } });

const cut = (page: Page, ms: number) => page.request.post("/api/__test/cut", { data: { ms } });
const overlay = (page: Page) => page.locator(".conn-lost");
const title = (page: Page) => page.locator(".topbar-title");
/** Lost with the page: still there means no reload. */
const mark = (page: Page) => page.evaluate(() => { (window as unknown as { mark: number }).mark = 1; });
const marked = (page: Page) => page.evaluate(() => (window as unknown as { mark?: number }).mark === 1);
/** Records whether the window ever showed, however briefly. */
const watch = (page: Page) => page.evaluate(() => {
  const w = window as unknown as { sawLost: boolean };
  w.sawLost = false;
  new MutationObserver(() => { if (document.querySelector(".conn-lost")) w.sawLost = true; })
    .observe(document.body, { childList: true, subtree: true });
});
const sawLost = (page: Page) => page.evaluate(() => (window as unknown as { sawLost: boolean }).sawLost);

async function openQueue(page: Page) {
  await page.goto("/");
  // as on an installed app: the service worker answers from its copy without network
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
  await page.reload();
  await page.locator(".tab-item", { hasText: "File d'attente" }).click();
  await expect(page.locator("table.tracks tbody tr")).toHaveCount(3);
  await mark(page);
  await watch(page);
}

test.describe("Network cut (#1131)", () => {
  test.beforeEach(async ({ page }) => { await page.request.post("/api/__test/reset"); });
  test.afterEach(async ({ page }) => { await page.request.post("/api/__test/reset"); });

  test("1 s: no window, no reload, same page, and the state is read again", async ({ page }) => {
    await openQueue(page);
    await cut(page, 1000);
    // changes while nobody listens
    await page.request.post("/api/__test/live");
    await expect(page.locator("table.tracks tbody tr")).toHaveCount(1);
    expect(await sawLost(page)).toBe(false);
    expect(await marked(page)).toBe(true);
    await expect(title(page)).toContainText("File d'attente");
  });

  test("long: the window after several seconds, gone at the return, no reload", async ({ page }) => {
    await openQueue(page);
    await cut(page, 60_000);
    // the trap: without network the service worker still answers
    expect(await page.evaluate(() => fetch("/api/state").then((r) => r.status))).toBe(200);
    await page.waitForTimeout(3000);
    await expect(overlay(page)).toHaveCount(0);
    await expect(overlay(page)).toBeVisible({ timeout: 8000 });
    await cut(page, 0);
    await expect(overlay(page)).toHaveCount(0);
    expect(await marked(page)).toBe(true);
    await expect(title(page)).toContainText("File d'attente");
  });

  test("first load, a long queue still arriving: no window, one socket", async ({ page }) => {
    let sockets = 0;
    await page.routeWebSocket(/\/ws\?/, (ws) => {
      sockets++;
      const server = ws.connectToServer();
      // opened at once, its messages 8 s later, as a long queue on a slow link
      const held: (string | Buffer)[] = [];
      let arrived = false;
      server.onMessage((m) => { if (arrived) ws.send(m); else held.push(m); });
      setTimeout(() => { arrived = true; held.forEach((m) => ws.send(m)); }, 8000);
    });
    await page.goto("/");
    await watch(page);
    await page.waitForTimeout(9000);
    expect(await sawLost(page)).toBe(false);
    expect(sockets).toBe(1);
  });

  test("another version of the server: the page is reloaded", async ({ page }) => {
    await openQueue(page);
    await page.request.post("/api/__test/build", { data: { git: "v0.9.1-1-gnewbuild" } });
    await cut(page, 1000);
    await expect.poll(() => marked(page).catch(() => true), { timeout: 8000 }).toBe(false);
  });

  test("a restart asked from the page shows the window at once (#380)", async ({ page }) => {
    await openQueue(page);
    await page.locator(".topbar .nav-toggle").click();
    await page.getByRole("button", { name: "Alimentation" }).click();
    await page.getByRole("button", { name: "Redémarrer Auris" }).click();
    await expect(page.locator(".toast")).toContainText("redémarré");
    await cut(page, 2000);
    await expect(overlay(page)).toBeVisible({ timeout: 1500 });
    await expect(overlay(page)).toHaveCount(0);
    expect(await marked(page)).toBe(true);
  });
});
