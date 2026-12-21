import { describe, expect, it } from "vitest";

import {
  canRunActions,
  displayState,
  managedStatusLine,
  safeHttpsUrl,
  statePill,
  stateLabel,
  stepLabel,
  stepsProgress,
  type RemoteAccess,
  type TailscaleStatus,
} from "./remoteAccess";

const cmds = (done: boolean[]): RemoteAccess["commands"] =>
  (["install", "up", "serve"] as const).map((id, i) => ({ id, command: `cmd-${id}`, done: done[i] }));

describe("remoteAccess (#850)", () => {
  it("labels the four states", () => {
    expect(stateLabel("not_installed")).toBe("Tailscale non installé");
    expect(stateLabel("stopped")).toBe("Tailscale arrêté");
    expect(stateLabel("not_published")).toBe("Pas encore publié");
    expect(stateLabel("ready")).toBe("Prêt");
  });

  it("colours only the ready state as ok and the others as warn", () => {
    expect(statePill("ready")).toBe("ok");
    expect(statePill("not_published")).toBe("warn");
    expect(statePill("stopped")).toBe("warn");
    expect(statePill("not_installed")).toBe("warn");
  });

  it("labels the three setup steps", () => {
    expect(stepLabel("install")).toBe("Installer Tailscale");
    expect(stepLabel("up")).toBe("Connecter la machine au tailnet");
    expect(stepLabel("serve")).toBe("Publier Auris en HTTPS");
  });

  it("only links an https address, never another scheme", () => {
    expect(safeHttpsUrl("https://box.tail1234.ts.net")).toBe("https://box.tail1234.ts.net");
    expect(safeHttpsUrl("https://box.tail1234.ts.net:8443")).toBe("https://box.tail1234.ts.net:8443");
    expect(safeHttpsUrl("javascript:alert(1)")).toBeNull();
    expect(safeHttpsUrl("http://box.tail1234.ts.net")).toBeNull();
    expect(safeHttpsUrl("not a url")).toBeNull();
    expect(safeHttpsUrl(null)).toBeNull();
    expect(safeHttpsUrl(undefined)).toBeNull();
  });

  it("counts the done steps and names the next one", () => {
    expect(stepsProgress(cmds([false, false, false]))).toEqual({ done: 0, total: 3, next: "install" });
    expect(stepsProgress(cmds([true, false, false]))).toEqual({ done: 1, total: 3, next: "up" });
    expect(stepsProgress(cmds([true, true, false]))).toEqual({ done: 2, total: 3, next: "serve" });
    expect(stepsProgress(cmds([true, true, true]))).toEqual({ done: 3, total: 3, next: null });
    expect(stepsProgress([])).toEqual({ done: 0, total: 0, next: null });
  });
});

describe("managed Tailscale binary (#874)", () => {
  const missing: TailscaleStatus = {
    installed: false,
    version: null,
    path: "tailscale",
    source: "path",
    managed_path: "/data/auris/bin/tailscale",
  };
  const remote = (state: RemoteAccess["state"]): RemoteAccess => ({
    state,
    commands: cmds([false, false, false]),
    https_port: 443,
    auris_port: 3000,
    security: { token_configured: true, behind_tls_proxy: false },
  });

  it("lines an installed Auris-managed binary like the yt-dlp row", () => {
    expect(
      managedStatusLine({ ...missing, installed: true, version: "1.106.7", path: "/data/auris/bin/tailscale", source: "data" }),
    ).toBe("Installé — v1.106.7 (géré par Auris) : /data/auris/bin/tailscale");
  });

  it("lines an installed PATH binary", () => {
    expect(managedStatusLine({ ...missing, installed: true, version: "1.106.7" })).toBe(
      "Installé — v1.106.7 (PATH) : tailscale",
    );
  });

  it("lines a missing binary with the managed destination", () => {
    expect(managedStatusLine(missing)).toBe(
      "Non trouvé (cherché : tailscale) — « Installer Tailscale » l'installe dans /data/auris/bin/tailscale",
    );
  });

  it("allows the up/serve actions only when a binary answers somewhere", () => {
    expect(canRunActions({ ...missing, installed: true }, null)).toBe(true);
    expect(canRunActions(null, remote("stopped"))).toBe(true);
    expect(canRunActions(null, remote("ready"))).toBe(true);
    expect(canRunActions(null, remote("not_installed"))).toBe(false);
    expect(canRunActions({ ...missing }, remote("not_installed"))).toBe(false);
    expect(canRunActions(null, null)).toBe(false);
  });

  it("badge follows the managed binary when the PATH probe finds none (#880)", () => {
    const managedOk: TailscaleStatus = { ...missing, installed: true, source: "data" };
    expect(displayState("not_installed", managedOk)).toBe("stopped");
    expect(displayState("not_installed", missing)).toBe("not_installed");
    expect(displayState("not_installed", null)).toBe("not_installed");
    expect(displayState("ready", managedOk)).toBe("ready");
    expect(displayState("not_published", null)).toBe("not_published");
  });
});
