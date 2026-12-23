import { expect, test, type Locator, type Page } from "@playwright/test";

// #901: primary buttons are outlined, so their text and border are read on
// whatever is behind them. The ground is sampled from the painted pixels: a
// theme pack may paint a gradient, which no variable tells.

const GOLD = "#D4AF37";
// [theme, saved accent, stylesheet of a pack]
const THEMES: [string, string, boolean][] = [
  ["dark", GOLD, false], ["light", GOLD, false],
  ["aurora", GOLD, true], ["classipod", GOLD, true], ["timon", GOLD, true], ["timon-light", GOLD, true],
  ["dark", "#aa00ff", false], // a preset too dark to be read as is on dark
];
const SOURCES = [{ id: "s1", name: "NAS", enabled: true, kind: "spotify" }];

type Measure = { text: number; border: number };

/** Lowest contrast of the text and of the border of a button over its real ground, in its current state. */
async function measure(page: Page, button: Locator): Promise<Measure> {
  await button.evaluate((el) => { el.style.transition = "none"; });
  const box = (await button.boundingBox())!;
  const style = await button.evaluate((el) => {
    const cs = getComputedStyle(el);
    return { color: cs.color, border: cs.borderTopColor, fill: cs.backgroundColor, opacity: Number(cs.opacity) };
  });
  await button.evaluate((el) => { el.style.opacity = "0"; });
  const png = (await page.screenshot({ clip: box, animations: "disabled" })).toString("base64");
  await button.evaluate((el) => { el.style.opacity = ""; el.style.transition = ""; });
  return page.evaluate(async ({ png, style }) => {
    const bytes = Uint8Array.from(atob(png), (c) => c.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const context = Object.assign(document.createElement("canvas"), { width: image.width, height: image.height })
      .getContext("2d", { willReadFrequently: true })!;
    // each layer over the photographed ground, as the browser composites the button
    const paint = (...layers: string[]) => {
      context.globalAlpha = 1;
      context.drawImage(image, 0, 0);
      context.globalAlpha = style.opacity;
      for (const color of layers) {
        context.fillStyle = color;
        context.fillRect(0, 0, image.width, image.height);
      }
      const { data } = context.getImageData(0, 0, image.width, image.height);
      const luminances: number[] = [];
      for (let i = 0; i < data.length; i += 4) {
        const [r, g, b] = [data[i], data[i + 1], data[i + 2]].map((c) => {
          const s = c / 255;
          return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
        });
        luminances.push(0.2126 * r + 0.7152 * g + 0.0722 * b);
      }
      return luminances;
    };
    const worst = (a: number[], b: number[]) =>
      a.reduce((min, x, i) => Math.min(min, (Math.max(x, b[i]) + 0.05) / (Math.min(x, b[i]) + 0.05)), 21);
    const ground = paint();
    const filled = paint(style.fill);
    return { text: worst(paint(style.color), filled), border: worst(paint(style.border), ground) };
  }, { png, style });
}

async function open(page: Page, theme: string, accent: string, isPack: boolean) {
  await page.request.put("/api/settings", { data: { appearance: { theme, accent, language: "fr", background: null } } });
  await page.goto("/");
  await page.waitForLoadState("networkidle");
  if (isPack) await page.waitForFunction(() => !!(document.getElementById("auris-theme-pack") as HTMLLinkElement | null)?.sheet);
}

const go = (page: Page, label: string) => page.locator(".nav-item", { hasText: label }).click();

test.describe("outlined primary buttons (#901)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
  });
  test.afterAll(async ({ request }) => {
    await request.post("/api/__test/reset");
  });

  for (const [theme, accent, isPack] of THEMES) {
    test(`${theme}, accent ${accent}: text >= 4.5:1 and border >= 3:1 on every ground`, async ({ page }) => {
      const check = async (button: Locator, where: string) => {
        await button.scrollIntoViewIfNeeded();
        for (const state of ["rest", "hover"]) {
          if (state === "hover") await button.hover();
          else await page.mouse.move(0, 0);
          const { text, border } = await measure(page, button);
          expect.soft(text, `${where}, ${state}: text`).toBeGreaterThanOrEqual(4.5);
          expect.soft(border, `${where}, ${state}: border`).toBeGreaterThanOrEqual(3);
        }
        await page.mouse.move(0, 0);
      };

      await open(page, theme, accent, isPack);
      await check(page.locator(".empty-actions .btn"), "Home without a source"); // page ground

      await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
      await page.reload();
      await go(page, "Sources");
      const add = page.getByRole("button", { name: "Ajouter une source" });
      await check(add, "Sources");
      await add.click();
      const save = page.locator(".modal-foot .btn:not(.ghost)");
      await expect(save).toBeDisabled();
      expect.soft((await measure(page, save)).text, "disabled in a modal: text").toBeGreaterThanOrEqual(3);
      await page.keyboard.press("Escape");

      await go(page, "Réglages");
      const group = page.locator(".set-group", { hasText: "Accès distant" });
      await group.locator(".set-group-head").click();
      await check(group.getByRole("button", { name: "Configurer Tailscale" }), "Remote access"); // card
      await check(group.getByRole("button", { name: "Configurer le jeton d'accès" }), "Remote access, amber note");
    });
  }

  test("ghost, danger, disabled and the player button keep their own look", async ({ page }) => {
    await open(page, "dark", GOLD, false);
    const paint = (selector: string) => page.evaluate((sel) => {
      const el = Object.assign(document.createElement("button"), { className: sel, textContent: "x" });
      document.querySelector(".content")!.append(el);
      const cs = getComputedStyle(el);
      const seen = { color: cs.color, border: cs.borderTopColor, fill: cs.backgroundColor, height: cs.height, radius: cs.borderTopLeftRadius };
      el.remove();
      return seen;
    }, selector);
    const gold = "rgb(212, 175, 55)", none = "rgba(0, 0, 0, 0)", box = { height: "40px", radius: "16px" };
    expect(await paint("btn")).toEqual({ color: gold, border: gold, fill: none, ...box });
    expect(await paint("btn sm")).toEqual({ color: gold, border: gold, fill: none, ...box, height: "32px" });
    expect(await paint("btn ghost")).toEqual({ color: "rgb(255, 255, 255)", border: "rgb(42, 42, 42)", fill: none, ...box });
    const danger = await paint("btn danger");
    expect(danger).toMatchObject({ color: "rgb(255, 255, 255)", border: none, ...box });
    expect(danger.fill).not.toBe(none);
    await expect(page.locator("footer.player .controls .play")).toHaveCSS("background-color", gold);
  });

  test("keyboard: the focus ring stands apart from the border", async ({ page }) => {
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
    await open(page, "dark", GOLD, false);
    await go(page, "Sources");
    const add = page.getByRole("button", { name: "Ajouter une source" });
    await add.focus();
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Tab");
    await expect(add).toBeFocused();
    await expect(add).toHaveCSS("outline-color", "rgb(212, 175, 55)");
    await expect(add).toHaveCSS("outline-style", "solid");
    await expect(add).toHaveCSS("outline-width", "2px");
    await expect(add).toHaveCSS("outline-offset", "2px");
    await expect(add).toHaveCSS("border-top-left-radius", "16px");
  });

  test("a disabled button takes no hover fill, reduced motion takes no scale", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await open(page, "dark", GOLD, false);
    await go(page, "Sources");
    const add = page.getByRole("button", { name: "Ajouter une source" }).first();
    await add.hover();
    await expect(add).toHaveCSS("transform", "none");
    await expect(add).not.toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
    await add.click();
    const save = page.locator(".modal-foot .btn:not(.ghost)");
    await save.hover({ force: true });
    await expect(save).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  });

  for (const background of ["cover", "image"]) {
    test(`an opaque ground under the text when the wallpaper is: ${background}`, async ({ page }) => {
      const white = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="white"/></svg>')}`;
      await page.route("**/api/library/cover/**", (route) => route.fulfill({
        contentType: "image/svg+xml", body: decodeURIComponent(white.split(",")[1]),
      }));
      const value = background === "cover" ? "cover" : white;
      await page.request.put("/api/settings", { data: { appearance: { theme: "dark", accent: GOLD, language: "fr", background: value } } });
      await page.goto("/");
      await page.waitForLoadState("networkidle");
      const button = page.locator(".empty-actions .btn");
      await expect(button).toHaveCSS("background-color", "rgb(18, 18, 18)");
      await button.hover();
      expect((await measure(page, button)).text).toBeGreaterThanOrEqual(4.5);
    });
  }
});
