// #1087: Settings > Music apps (Subsonic, MPD, DLNA speaker), for desktop and
// phone, dark and light, with and without an access token, and with the MPD
// port taken. On a build without the section, the two places that held these
// settings are captured instead ("Partage" and "Réseau").

import { join } from "node:path";

const DEVICES = [
  { name: "desktop", viewport: { width: 1280, height: 1500 } },
  { name: "phone", viewport: { width: 390, height: 2400 } },
];

export function musicAppsScenario({ BASE, OUT, post }) {
  // the whole settings, as the page sends them
  async function signIn(theme, token) {
    const settings = await (await fetch(`${BASE}/api/settings`)).json();
    const res = await fetch(`${BASE}/api/settings`, {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        ...settings,
        appearance: { ...settings.appearance, theme },
        system: { ...settings.system, access_token: token ? "mock-token-1087" : "" },
      }),
    });
    if (!res.ok) throw new Error(`PUT /api/settings -> ${res.status}`);
  }

  async function capture(page, name, title) {
    const group = page.locator(".set-group", { has: page.getByText(title, { exact: true }).and(page.locator(".set-group-title")) });
    await group.locator(".set-group-head").click();
    await page.waitForTimeout(400);
    await group.screenshot({ path: join(OUT, `issue-1087-${name}.png`) });
  }

  async function shoot(page, { device, theme, token, portTaken }) {
    await post("/api/__test/reset");
    // a build without the section has no such mock route, and nothing to show
    if (portTaken && !(await post("/api/__test/music-apps", { mpd_error: "port_in_use" }).then(() => true, () => false))) return;
    await signIn(theme, token);
    await page.goto(BASE + "/", { waitUntil: "networkidle" });
    // the phone menu is off canvas: a DOM click reaches it at every width
    await page.evaluate(() => {
      [...document.querySelectorAll(".nav-item")].find((el) => el.textContent.trim().startsWith("Réglages")).click();
    });
    await page.locator(".set-group").first().waitFor();
    const suffix = [device, theme, portTaken ? "port-taken" : token ? "token" : "no-token"].join("-");
    const apps = page.locator(".set-group-title", { hasText: "Applications musicales" });
    if ((await apps.count()) > 0) {
      await capture(page, suffix, "Applications musicales");
    } else if (!portTaken) {
      await capture(page, `${suffix}-share`, "Partage");
      await capture(page, `${suffix}-network`, "Réseau");
    }
  }

  return async (page) => {
    for (const { name: device, viewport } of DEVICES) {
      await page.setViewportSize(viewport);
      for (const theme of ["dark", "light"]) {
        for (const token of [false, true]) await shoot(page, { device, theme, token });
        await shoot(page, { device, theme, token: false, portTaken: true });
      }
    }
  };
}
