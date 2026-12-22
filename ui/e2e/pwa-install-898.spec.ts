import { devices, expect, test, type Page } from "@playwright/test";

// #898 — the PWA install offer is one line under the header, on phones only:
// Android replays the kept `beforeinstallprompt`, iOS gets instructions, the
// line can be closed for good and brought back from Settings > System.

const phone = (name: string, width: number, height: number) => {
  const { defaultBrowserType: _engine, ...descriptor } = devices[name];
  return { ...descriptor, viewport: { width, height } };
};

/** Chromium only fires the event on a secure, installable page: dispatch it, counting prompt(). */
async function offer(page: Page) {
  await page.evaluate(() => {
    const w = window as Window & { prompts?: number };
    w.prompts ??= 0;
    window.dispatchEvent(Object.assign(new Event("beforeinstallprompt", { cancelable: true }), {
      prompt: async () => { w.prompts!++; },
    }));
  });
}
const prompts = (page: Page) => page.evaluate(() => (window as Window & { prompts?: number }).prompts);

const line = (page: Page) => page.locator(".install-line");
const row = (page: Page) => page.locator(".set-row", { hasText: "Installer l'app" });

async function openSettings(page: Page) {
  await page.locator(".tabbar button", { hasText: "Réglages" }).click();
  await expect(row(page)).toBeVisible();
}

/** The line sits between the header and the player bar, inside the screen. */
async function expectInFlow(page: Page) {
  const box = (await line(page).boundingBox())!;
  const top = (await page.locator(".topbar").boundingBox())!;
  const player = (await page.locator("footer.player").boundingBox())!;
  expect(box.y).toBeGreaterThanOrEqual(top.y + top.height - 1);
  expect(box.y + box.height).toBeLessThan(player.y);
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize()!.width);
  expect(await line(page).evaluate((el) => getComputedStyle(el).position)).toBe("static");
}

/** A real tap: Playwright refuses it when another element covers the button. */
async function expectPlayWorks(page: Page) {
  const button = page.locator("footer.player").getByRole("button", { name: /^(Lecture|Pause)$/ });
  const before = await button.getAttribute("aria-label");
  await button.click();
  await expect(button).not.toHaveAttribute("aria-label", before!);
}

test.beforeEach(async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.goto("/");
  await expect(page.locator(".topbar-title").first()).toBeVisible();
});

for (const [width, height] of [[360, 740], [390, 844], [430, 932]]) {
  test.describe(`Android ${width} px`, () => {
    test.use(phone("Pixel 7", width, height));

    test("the line leaves the player bar free and Add opens the prompt once", async ({ page }) => {
      await expect(line(page)).toHaveCount(0); // the browser has not offered yet
      await offer(page);
      await expectInFlow(page);
      await expectPlayWorks(page);
      await line(page).getByRole("button", { name: "Ajouter" }).click();
      expect(await prompts(page)).toBe(1);
      await expect(line(page)).toHaveCount(0);
    });
  });
}

test.describe("Android: closing", () => {
  test.use(phone("Pixel 7", 390, 844));

  test("closing lasts across visits, Settings brings the line back", async ({ page }) => {
    await offer(page);
    await line(page).getByRole("button", { name: "Fermer" }).click();
    await expect(line(page)).toHaveCount(0);

    await page.reload();
    await expect(page.locator(".topbar-title").first()).toBeVisible();
    await offer(page);
    await openSettings(page);
    await expect(row(page).getByRole("button", { name: "Ajouter" })).toBeVisible();
    await expect(line(page)).toHaveCount(0);

    await row(page).getByRole("button", { name: "Proposer à nouveau" }).click();
    await expect(line(page)).toBeVisible();
    await expect(page.locator(".toast")).toContainText("de nouveau");
    await expect(row(page).getByRole("button", { name: "Proposer à nouveau" })).toHaveCount(0);
  });

  test("installing the app hides the line", async ({ page }) => {
    await offer(page);
    await expect(line(page)).toBeVisible();
    await page.evaluate(() => window.dispatchEvent(new Event("appinstalled")));
    await expect(line(page)).toHaveCount(0);
  });
});

for (const [name, width, height] of [["iPhone 13", 360, 740], ["iPhone 13", 430, 932]] as const) {
  test.describe(`iOS ${width} px`, () => {
    test.use(phone(name, width, height));

    test("the line gives the Share instructions and can be closed", async ({ page }) => {
      await expect(line(page)).toContainText("Partager");
      await expect(line(page).locator("p svg")).toBeVisible();
      await expect(line(page).getByRole("button", { name: "Ajouter" })).toHaveCount(0);
      await expectInFlow(page);
      await expectPlayWorks(page);
      await line(page).getByRole("button", { name: "Fermer" }).click();
      await page.reload();
      await openSettings(page);
      await expect(line(page)).toHaveCount(0);
      await expect(row(page)).toContainText("Partager");
    });
  });
}

test.describe("Computer", () => {
  test("no line; Settings keeps the browser's install one click away", async ({ page }) => {
    await offer(page);
    await page.locator(".nav-item", { hasText: "Réglages" }).first().click();
    await row(page).getByRole("button", { name: "Ajouter" }).click();
    expect(await prompts(page)).toBe(1);
    await expect(row(page)).toContainText("Sur un téléphone");
    await expect(line(page)).toHaveCount(0);
  });
});
