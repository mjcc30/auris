import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { lazy } from "./lazyView";
import { all, host, installDom } from "./testDom";

afterEach(() => { vi.unstubAllGlobals(); });

const Page = ({ name }: { name: string }) => <p className={name} />;
const drawn = (box: ReturnType<typeof host>) => all(box).filter((el) => el.nodeName === "P").length;

describe("lazy", () => {
  it("draws the page as soon as its code is there, then at once", async () => {
    const createRoot = await installDom();
    let arrived = (_: { default: typeof Page }) => {};
    const load = vi.fn(() => new Promise<{ default: typeof Page }>((done) => { arrived = done; }));
    const View = lazy(load);

    const box = host();
    const root = createRoot(box as unknown as HTMLElement);
    await act(async () => root.render(<View name="a" />));
    expect(drawn(box)).toBe(0);
    // No timer: React 19 holds back what a Suspense boundary reveals for 300 ms (#1187).
    await act(async () => arrived({ default: Page }));
    expect(drawn(box)).toBe(1);
    await act(async () => root.unmount());

    const again = host();
    const second = createRoot(again as unknown as HTMLElement);
    act(() => second.render(<View name="b" />));
    expect(drawn(again)).toBe(1);
    expect(load).toHaveBeenCalledTimes(1);
    await act(async () => second.unmount());
  });

  it("fails like any drawing error when the code cannot be loaded", async () => {
    const createRoot = await installDom();
    const View = lazy<typeof Page>(() => Promise.reject(new Error("offline")));
    const root = createRoot(host() as unknown as HTMLElement);
    await expect(act(async () => root.render(<View name="a" />))).rejects.toThrow("offline");
  });
});
