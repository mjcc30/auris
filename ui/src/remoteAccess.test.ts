import { describe, expect, it } from "vitest";

import {
  safeHttpsUrl,
  statePill,
  stateLabel,
  stepLabel,
  stepsProgress,
  type RemoteAccess,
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
