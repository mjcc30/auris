// #1058: the memory of the pages already seen.
// No DOM library in the repository: the component draws nothing and notes what it was given.

import { act } from "react";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import { bustCache, cached, clearCache, MAX_ENTRIES, peek, preload, query, useCached } from "./pageCache";

const TTL = 1000;
type Row = { id: string };
let answer: (key: string) => Promise<Row[]>;
const load = vi.fn((key: string) => answer(key));
const page = query((key: string) => key, TTL, load);
const rows = (...ids: string[]): Row[] => ids.map((id) => ({ id }));

let createRoot: typeof import("react-dom/client").createRoot;
const doc = { nodeType: 9, addEventListener() {}, removeEventListener() {} };
beforeAll(async () => {
  vi.stubGlobal("window", { document: doc, HTMLIFrameElement: class {}, addEventListener() {}, removeEventListener() {} });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  ({ createRoot } = await import("react-dom/client"));
});
afterAll(() => { vi.unstubAllGlobals(); });

beforeEach(() => {
  vi.useFakeTimers();
  clearCache();
  load.mockClear();
  answer = async () => rows("a");
});
afterEach(() => { vi.useRealTimers(); });

/** Opens a page; `draws` holds what each drawing was given, first one included. */
async function open(first: string) {
  const draws: { data: Row[] | null; error: string | null }[] = [];
  function Page({ k }: { k: string }) {
    const { data, error } = useCached(page, k);
    draws.push({ data, error });
    return null;
  }
  const host = { nodeType: 1, nodeName: "DIV", tagName: "DIV", ownerDocument: doc, namespaceURI: "http://www.w3.org/1999/xhtml", addEventListener() {}, removeEventListener() {} };
  const root = createRoot(host as unknown as Element);
  const show = (k: string) => act(async () => { root.render(<Page k={k} />); });
  await show(first);
  return { draws, show, last: () => draws[draws.length - 1], close: () => act(async () => { root.unmount(); }) };
}

describe("useCached", () => {
  it("draws what is in memory at once, whatever its age, then what changed", async () => {
    await page("k");
    vi.advanceTimersByTime(TTL * 1000);
    answer = async () => rows("a", "b");
    const view = await open("k");
    expect(view.draws[0].data).toEqual(rows("a"));
    expect(view.last().data).toEqual(rows("a", "b"));
    await view.close();
  });

  it("asks nothing when the memory is recent", async () => {
    await page("k");
    const view = await open("k");
    expect(load).toHaveBeenCalledTimes(1);
    await view.close();
  });

  it("does not draw again when the answer is the same", async () => {
    await page("k");
    vi.advanceTimersByTime(TTL + 1);
    const view = await open("k");
    expect(load).toHaveBeenCalledTimes(2);
    expect(view.draws).toHaveLength(1);
    await view.close();
  });

  it("keeps what is shown when the background request fails", async () => {
    await page("k");
    vi.advanceTimersByTime(TTL + 1);
    answer = async () => { throw new Error("HTTP 500"); };
    const view = await open("k");
    expect(view.last().data).toEqual(rows("a"));
    await view.close();
  });

  it("gives the error when there is nothing to show", async () => {
    answer = async () => { throw new Error("HTTP 500"); };
    const view = await open("k");
    expect(view.last()).toEqual({ data: null, error: "HTTP 500" });
    await view.close();
  });

  it("never draws the data of the page before", async () => {
    answer = async (key) => rows(key);
    const view = await open("one");
    const seen = view.draws.length;
    await view.show("two");
    expect(view.draws.slice(seen).map((d) => d.data?.[0].id ?? null)).not.toContain("one");
    expect(view.last().data).toEqual(rows("two"));
    await view.close();
  });

  it("asks again on an open page after a change made by the user", async () => {
    const view = await open("k");
    answer = async () => rows("new");
    await act(async () => { bustCache("k"); });
    expect(view.last().data).toEqual(rows("new"));
    await view.close();
  });
});

describe("cached", () => {
  it("makes one request for two callers", async () => {
    const [a, b] = await Promise.all([page("k"), page("k")]);
    expect(load).toHaveBeenCalledTimes(1);
    expect(a).toBe(b);
  });

  it("forgets the pages busted, and only them", async () => {
    await page("albums");
    await page("sources");
    bustCache("album");
    expect(peek("albums")).toBeNull();
    expect(peek("sources")).not.toBeNull();
  });

  it("drops an answer asked before the change", async () => {
    let old!: (r: Row[]) => void;
    answer = () => new Promise((done) => { old = done; });
    const early = page("k");
    bustCache("k");
    answer = async () => rows("new");
    old(rows("old"));
    expect(await early).toEqual(rows("new"));
    expect(peek("k")).toEqual(rows("new"));
  });

  it("is limited: the least recently used leaves first", async () => {
    for (let i = 0; i < MAX_ENTRIES; i++) await page(`p${i}`);
    peek("p0");
    await page("one more");
    expect(peek("p0")).not.toBeNull();
    expect(peek("p1")).toBeNull();
    expect(peek("p2")).not.toBeNull();
  });

  it("asks again after an error", async () => {
    answer = async () => { throw new Error("no"); };
    await expect(cached("k", TTL, () => load("k"))).rejects.toThrow("no");
    answer = async () => rows("a");
    expect(await page("k")).toEqual(rows("a"));
  });
});

describe("preload", () => {
  beforeEach(() => { vi.useRealTimers(); });
  afterEach(() => { vi.stubGlobal("navigator", {}); });

  it("loads the pages one after the other", async () => {
    vi.stubGlobal("navigator", {});
    let now = 0;
    let most = 0;
    const slow = (key: string) => () => cached(key, TTL, async () => {
      most = Math.max(most, ++now);
      await new Promise((done) => setTimeout(done, 5));
      now--;
      return key;
    });
    void slow("page being shown")();
    await preload([slow("a"), slow("b"), slow("c")]);
    expect(most).toBe(1);
    expect([peek("a"), peek("b"), peek("c")]).toEqual(["a", "b", "c"]);
  });

  it("loads nothing when the phone saves data", async () => {
    vi.stubGlobal("navigator", { connection: { saveData: true } });
    await preload([() => page("a")]);
    expect(load).not.toHaveBeenCalled();
  });
});
