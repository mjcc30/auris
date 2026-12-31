import { expect, type Locator, test } from "@playwright/test";

// #968: a long press on a button selects a word of its label and opens the
// phone's Copy menu. Labels of controls cannot be selected; titles, addresses
// and commands stay selectable.

const userSelect = (target: Locator) =>
  target.first().evaluate((el) => {
    const style = getComputedStyle(el) as CSSStyleDeclaration & { webkitUserSelect?: string };
    return style.userSelect || style.webkitUserSelect;
  });

test.describe("text of a control is not selected (#968)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: [{ id: "mock-nas", name: "NAS — FLAC", enabled: true, kind: "smb", host: "192.0.2.129", share: "musique" }], health: {} } });
    await page.goto("/");
    await page.waitForLoadState("networkidle");
  });

  test("buttons, navigation entries and sources", async ({ page }) => {
    for (const selector of ["button.icon-btn", ".nav-item", ".src-item", "footer.player .cover[role='button'], footer.player button"]) {
      expect(await userSelect(page.locator(selector)), selector).toBe("none");
    }
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    expect(await userSelect(page.getByRole("button", { name: "Ajouter une source" }))).toBe("none");
    await page.locator(".nav-item", { hasText: "Parcourir" }).dblclick();
    expect(await page.evaluate(() => String(getSelection()))).toBe("");
  });

  test("track titles and commands stay selectable", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "File d'attente" }).click();
    const title = page.locator("table.tracks td .cell-name").first();
    await expect(title).toBeVisible();
    expect(await userSelect(title)).not.toBe("none");
    await title.dblclick({ position: { x: 5, y: 5 } });
    expect(await page.evaluate(() => String(getSelection()))).not.toBe("");

    await page.locator(".nav-item", { hasText: "Réglages" }).click();
    await page.locator(".set-group").first().waitFor();
    const command = page.locator(".content").evaluate((main) => {
      main.insertAdjacentHTML("afterbegin", '<code class="ra-cmd">tailscale up</code><div class="ma-copy"><code>192.0.2.10:6600</code></div>');
      return [...main.querySelectorAll(".ra-cmd, .ma-copy code")].map((el) => getComputedStyle(el).userSelect || getComputedStyle(el).getPropertyValue("-webkit-user-select"));
    });
    expect(await command).not.toContain("none");
  });
});
