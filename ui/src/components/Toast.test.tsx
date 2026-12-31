// #904: the toast is announced, and an error is drawn differently from a message.

import { act } from "react";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import { all, type El, host, installDom } from "../testDom";
import { type Say, ToastRegion, useToast } from "./Toast";

let createRoot: typeof import("react-dom/client").createRoot;
beforeAll(async () => { vi.useFakeTimers(); createRoot = await installDom({ setTimeout, clearTimeout }); });
afterAll(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

let say: Say;
let container: El;
let root: ReturnType<typeof createRoot>;
function Harness() {
  const toast = useToast();
  say = toast.say;
  return <ToastRegion toast={toast.toast} />;
}
beforeEach(async () => {
  container = host();
  root = createRoot(container as unknown as Element);
  await act(async () => root.render(<Harness />));
});
afterEach(async () => { await act(async () => root.unmount()); });

const region = (role: string) => all(container).find((e) => e.attributes.role === role)!;
const toastIn = (role: string) => all(region(role)).find((e) => e.attributes.class?.split(" ").includes("toast"));
const icon = (role: string) => all(region(role)).find((e) => e.nodeName === "svg");

describe("toast (#904)", () => {
  it("has both live regions in the page before any message", () => {
    expect(region("status")).toBeDefined();
    expect(region("alert")).toBeDefined();
    expect(container.textContent).toBe("");
  });

  it("announces a message as a status, without the error mark", async () => {
    const before = region("status");
    await act(async () => say("Source ajoutée"));
    expect(region("status")).toBe(before);
    expect(toastIn("status")!.textContent).toBe("Source ajoutée");
    expect(toastIn("status")!.attributes.class).toBe("toast");
    expect(icon("status")).toBeUndefined();
    expect(region("alert").textContent).toBe("");
  });

  it("announces an error as an alert, with its own class and an icon", async () => {
    await act(async () => say("Scan impossible", "error"));
    expect(toastIn("alert")!.textContent).toBe("Scan impossible");
    expect(toastIn("alert")!.attributes.class).toBe("toast error");
    expect(icon("alert")).toBeDefined();
    expect(region("status").textContent).toBe("");
  });

  // The engine sends `error` then `info` in the same call when it skips a failed track.
  it("keeps an error when a message follows it, each with its own delay", async () => {
    await act(async () => say("Scan impossible", "error"));
    await act(async () => { vi.advanceTimersByTime(1000); });
    await act(async () => say("titre suivant dans 5 s"));
    expect(toastIn("alert")?.textContent).toBe("Scan impossible");
    expect(toastIn("status")?.textContent).toBe("titre suivant dans 5 s");
    await act(async () => { vi.advanceTimersByTime(3500); });
    expect(toastIn("alert")).toBeUndefined();
    expect(toastIn("status")).toBeDefined();
    await act(async () => { vi.advanceTimersByTime(1000); });
    expect(toastIn("status")).toBeUndefined();
  });

  it("replaces an older error with a newer one", async () => {
    await act(async () => say("Scan impossible", "error"));
    await act(async () => say("Sortie audio perdue", "error"));
    expect(region("alert").textContent).toBe("Sortie audio perdue");
  });

  it("goes away after 4.5 s, the regions stay", async () => {
    await act(async () => say("Scan impossible", "error"));
    await act(async () => { vi.advanceTimersByTime(4499); });
    expect(toastIn("alert")).toBeDefined();
    await act(async () => { vi.advanceTimersByTime(1); });
    expect(toastIn("alert")).toBeUndefined();
    expect(region("alert")).toBeDefined();
  });
});
