// #1128: the server names a version `v0.9.1` (release), `0.9.1` (Docker image)
// or `nightly-<sha>`; the page shows `v0.9.1` or `nightly-<sha>`, never `vv…`.

import { act, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";

import { type UpdateInfo } from "./api";
import { UpdateModal, type UpdatePhase } from "./components/UpdateModal";
import { host, installDom } from "./testDom";
import { versionName } from "./text";
import { useSystemSection } from "./views/settings/SystemSection";

const FORMS: [string, string][] = [
  ["v0.9.1", "v0.9.1"],
  ["0.9.1", "v0.9.1"],
  ["nightly-6dc382ee", "nightly-6dc382ee"],
];

const info = (latest: string, available: boolean): UpdateInfo => ({
  current_version: "0.9.0", latest_version: latest, update_available: available, release_url: null,
  checked_at: 1767000000, channel: latest.startsWith("nightly") ? "nightly" : "stable",
  notes: "- a fix", published_at: "2026-12-12T10:00:00Z",
});

/** No "v" before a "v" nor before "nightly". */
const DOUBLED = /v(?=v\d|nightly-)/;

describe("versionName (#1128)", () => {
  it.each(FORMS)("%s is shown as %s", (given, shown) => {
    expect(versionName(given)).toBe(shown);
  });

  it("leaves an unknown version alone", () => {
    expect(versionName("?")).toBe("?");
    expect(versionName("nightly")).toBe("nightly");
  });
});

describe("update window (#1128)", () => {
  const render = (latest: string, phase: UpdatePhase, available = true) =>
    renderToStaticMarkup(<UpdateModal initialInfo={info(latest, available)} initialPhase={phase} onClose={() => {}} say={() => {}} />);

  it.each(FORMS)("latest %s reads %s in every state of the window", (latest, shown) => {
    const notice = render(latest, "ready");
    expect(notice).toContain(`Auris ${shown} est disponible (version installée : v0.9.0).`);
    expect(notice).toMatch(new RegExp(`upd-changelog-head">${shown} \\(`));
    const installing = render(latest, "installing");
    expect(installing).toContain(`Téléchargement et installation de ${shown}…`);
    expect(installing).toContain(`aria-label="Téléchargement et installation de ${shown}…"`);
    const installed = render(latest, "installed");
    expect(installed).toContain(`Version ${shown} installée`);
    const upToDate = render(latest, "ready", false);
    expect(upToDate).toContain(`v0.9.0 (dernière : ${shown} ·`);
    for (const html of [notice, installing, installed, upToDate]) expect(html).not.toMatch(DOUBLED);
  });
});

describe("settings, System section (#1128)", () => {
  let createRoot: typeof import("react-dom/client").createRoot;
  beforeAll(async () => { createRoot = await installDom(); });
  afterAll(() => { vi.unstubAllGlobals(); });

  /** Badge and line of the "Update" row, once the check has answered. */
  async function read(latest: string, available: boolean) {
    vi.stubGlobal("fetch", async (url: string) =>
      new Response(JSON.stringify(url.includes("/api/system/update") ? info(latest, available) : {}), { headers: { "content-type": "application/json" } }));
    let badge: ReactNode;
    function Harness() {
      const { section } = useSystemSection({
        settings: { system: {} } as never, system: null, updateSettings: async () => {}, refresh: async () => {}, say: () => {},
        show: (label) => label === "Mise à jour",
      });
      badge = section?.badge;
      return <>{section?.rows}</>;
    }
    const container = host();
    const root = createRoot(container as unknown as Element);
    await act(async () => root.render(<Harness />));
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
    const line = container.textContent;
    await act(async () => root.unmount());
    return { badge, line };
  }

  it.each(FORMS)("latest %s reads %s in the line and the badge", async (latest, shown) => {
    const found = await read(latest, true);
    expect(found.badge).toBe(`${shown} disponible`);
    expect(found.line).toContain(`${shown} disponible (installée : v0.9.0)`);
    const upToDate = await read(latest, false);
    expect(upToDate.badge).toBeUndefined();
    expect(upToDate.line).toContain(`À jour — v0.9.0 (dernière : ${shown})`);
    for (const text of [found.badge!, found.line, upToDate.line]) expect(text).not.toMatch(DOUBLED);
  });
});
