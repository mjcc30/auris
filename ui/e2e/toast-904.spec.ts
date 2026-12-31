import { expect, test } from "@playwright/test";

// #904: an error toast is announced and drawn differently from a message, and
// the messages of the engine (`error`, `warning`, `info`, `alarm`) reach it.

// The page's socket, so a test can push an event to it as the engine does.
let socket: import("@playwright/test").WebSocketRoute | undefined;
const event = async (type: string, message: string) => {
  await expect.poll(() => !!socket).toBe(true);
  socket!.send(JSON.stringify({ type, payload: { message } }));
};

test.describe("toast (#904)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    socket = undefined;
    await page.routeWebSocket(/\/ws\?/, (ws) => { ws.connectToServer(); socket = ws; });
    await page.goto("/");
    await page.waitForLoadState("networkidle");
  });

  test("the live regions are in the page before any message", async ({ page }) => {
    await expect(page.locator(".toast-region [role='status']")).toBeAttached();
    await expect(page.locator(".toast-region [role='alert']")).toBeAttached();
  });

  test("an error of the engine is an alert with a red border and an icon", async ({ page }) => {
    await event("error", "peripherique audio: introuvable");
    const toast = page.locator(".toast-region [role='alert'] .toast");
    await expect(toast).toHaveText("peripherique audio: introuvable");
    await expect(toast.locator("svg")).toBeVisible();
    const colors = await toast.evaluate((el) => {
      const probe = document.createElement("i");
      probe.style.color = "var(--error)";
      el.append(probe);
      const error = getComputedStyle(probe).color;
      probe.remove();
      return { error, border: getComputedStyle(el).borderLeftColor };
    });
    expect(colors.border).toBe(colors.error);
  });

  test("on a phone the toast leaves the player bar free", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await event("error", "peripherique audio: introuvable");
    const toast = page.locator(".toast-region .toast");
    await expect(toast).toBeVisible();
    // polled: the entrance animation moves the toast up by a few pixels
    await expect.poll(async () => {
      const [box, player] = await Promise.all([toast.boundingBox(), page.locator("footer.player").boundingBox()]);
      return box!.y + box!.height - player!.y;
    }).toBeLessThanOrEqual(0);
  });

  test("on a phone a long toast keeps the same margin on both sides", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await event("error", "ouverture http://127.0.0.1:9/broken.flac: erreur reseau: error sending request");
    const toast = page.locator(".toast-region .toast");
    await expect(toast).toBeVisible();
    const box = (await toast.boundingBox())!;
    expect([box.x, 390 - box.x - box.width]).toEqual([16, 16]);
  });

  // What the engine sends, in one call, when it skips a track that failed.
  test("the info that follows an error leaves it readable, one below the other", async ({ page }) => {
    await event("error", "flux interrompu");
    await event("info", "titre suivant dans 5 s");
    const error = page.locator(".toast-region [role='alert'] .toast");
    const info = page.locator(".toast-region [role='status'] .toast");
    await expect(info).toHaveText("titre suivant dans 5 s");
    await expect(error).toHaveText("flux interrompu");
    // polled: the entrance animation moves each toast up by a few pixels
    await expect.poll(async () => {
      const [a, b] = await Promise.all([info.boundingBox(), error.boundingBox()]);
      return Math.round(b!.y - (a!.y + a!.height));
    }).toBe(8);
  });

  test("any other message of the engine is a status", async ({ page }) => {
    await event("info", "titre suivant dans 5 s");
    await expect(page.locator(".toast-region [role='status'] .toast")).toHaveText("titre suivant dans 5 s");
    await expect(page.locator(".toast-region [role='alert']")).toBeEmpty();
  });
});
