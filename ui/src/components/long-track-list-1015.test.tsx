// #1015: the shared track table draws a long list in parts; playing, moving and
// the playing mark keep working on the whole list.
// The repository has no DOM library: just enough DOM for react-dom to mount and
// update the table; a click calls the React handler of the node.

import { act, type ComponentProps } from "react";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import { type Track } from "../api";

import { TrackTable } from "./TrackTable";

class El {
  childNodes: El[] = [];
  parentNode: El | null = null;
  style = { setProperty() {} };
  constructor(readonly nodeType: number, readonly nodeName: string, public nodeValue = "") {}
  get tagName() { return this.nodeName; }
  get ownerDocument() { return doc; }
  get namespaceURI() { return "http://www.w3.org/1999/xhtml"; }
  get firstChild() { return this.childNodes[0] ?? null; }
  get textContent(): string { return this.nodeType === 3 ? this.nodeValue : this.childNodes.map((c) => c.textContent).join(""); }
  set textContent(v: string) { this.childNodes = v ? [new El(3, "#text", v)] : []; }
  appendChild(c: El) { return this.insertBefore(c, null); }
  insertBefore(c: El, ref: El | null) {
    c.parentNode?.removeChild(c);
    this.childNodes.splice(ref ? this.childNodes.indexOf(ref) : this.childNodes.length, 0, c);
    c.parentNode = this;
    return c;
  }
  removeChild(c: El) {
    this.childNodes.splice(this.childNodes.indexOf(c), 1);
    c.parentNode = null;
    return c;
  }
  get rows() { return this.childNodes; }
  querySelector() { return all(this).find((e) => e.nodeName === "BUTTON") ?? null; }
  closest() { return null; }
  focus() { doc.activeElement = this; }
  setAttribute() {}
  removeAttribute() {}
  addEventListener() {}
  removeEventListener() {}
}
const doc = Object.assign(new El(9, "#document"), {
  activeElement: null as El | null,
  createElement: (name: string) => new El(1, name.toUpperCase()),
  createElementNS: (_ns: string, name: string) => new El(1, name),
  createTextNode: (text: string) => new El(3, "#text", text),
});

type Props = { onClick?: (e: unknown) => void; title?: string; "aria-current"?: string };
const propsOf = (el: El) => Object.entries(el).find(([k]) => k.startsWith("__reactProps$"))![1] as Props;
const all = (el: El): El[] => [el, ...el.childNodes.flatMap(all)];

let createRoot: typeof import("react-dom/client").createRoot;
beforeAll(async () => {
  vi.stubGlobal("window", { document: doc, HTMLIFrameElement: class {}, addEventListener() {}, removeEventListener() {} });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  ({ createRoot } = await import("react-dom/client"));
});
afterAll(() => { vi.unstubAllGlobals(); });
beforeEach(() => { vi.useFakeTimers(); doc.activeElement = null; });
afterEach(() => { vi.useRealTimers(); });

const list = (count: number, prefix = "t"): Track[] => Array.from({ length: count }, (_, i) => ({
  id: `${prefix}${i}`, title: `Track ${prefix}${i}`, artist: "Artist", album: "Blue", album_artist: "Artist",
  duration_secs: 60, track_number: 1, disc_number: 1, year: 1991, genre: "Rock", uri: `src://s/${prefix}${i}.flac`,
  source_id: "s", format: null, size_bytes: null, has_cover: false,
}));

async function mount(props: ComponentProps<typeof TrackTable>) {
  const host = new El(1, "DIV");
  const root = createRoot(host as unknown as Element);
  const render = (next: ComponentProps<typeof TrackTable>) => act(async () => root.render(<TrackTable {...next} />));
  await render(props);
  const rows = () => all(host).find((e) => e.nodeName === "TBODY")!.childNodes;
  const more = () => all(host).find((e) => e.nodeName === "BUTTON" && e.textContent.startsWith("Voir plus"));
  const click = (el: El) => act(async () => { propsOf(el).onClick!({ stopPropagation() {}, currentTarget: el }); });
  const press = () => click(more()!);
  const title = (row: El) => all(row).find((e) => e.nodeName === "TD" && e.textContent.startsWith("Track "))!.textContent;
  return { render, rows, more, click, press, title };
}

// Thousands of rows in a fake DOM are slow, more so under coverage.
describe("TrackTable: long lists (#1015)", { timeout: 60_000 }, () => {
  it("draws the first 200 rows and says how many remain", async () => {
    const view = await mount({ tracks: list(3600), playAll() {} });
    expect(view.rows()).toHaveLength(200);
    expect(view.more()!.textContent).toBe("Voir plus (3400 restantes)");
  });

  it("has no button when the whole list is drawn", async () => {
    const view = await mount({ tracks: list(200), playAll() {} });
    expect(view.rows()).toHaveLength(200);
    expect(view.more()).toBeUndefined();
  });

  it("draws every row of a list its view already loads by pages", async () => {
    const view = await mount({ tracks: list(600), paged: true, playAll() {} });
    expect(view.rows()).toHaveLength(600);
    expect(view.more()).toBeUndefined();
  });

  it("plays the rest of the whole list from a row", async () => {
    const tracks = list(3600);
    const playAll = vi.fn();
    const view = await mount({ tracks, playAll });
    await view.click(view.rows()[199]);
    await act(async () => { vi.runAllTimers(); });
    expect(playAll).toHaveBeenCalledWith(tracks.slice(199));
  });

  it("reaches the end of 3,600 rows in five presses", async () => {
    const view = await mount({ tracks: list(3600), playAll() {} });
    const counts: number[] = [];
    while (view.more()) {
      await view.press();
      counts.push(view.rows().length);
    }
    expect(counts).toEqual([400, 800, 1600, 2600, 3600]);
    expect(view.title(view.rows()[3599])).toBe("Track t3599");
  });

  it("starts again for another list, and keeps the rows of a slightly changed one", async () => {
    const tracks = list(450);
    const view = await mount({ tracks, playAll() {} });
    await view.press();
    // Removed, added, moved.
    await view.render({ tracks: tracks.slice(1), playAll() {} });
    expect(view.rows()).toHaveLength(400);
    await view.render({ tracks: [...tracks, ...list(1, "new")], playAll() {} });
    expect(view.rows()).toHaveLength(400);
    await view.render({ tracks: [...tracks].reverse(), playAll() {} });
    expect(view.rows()).toHaveLength(400);
    await view.render({ tracks: list(450, "other"), playAll() {} });
    expect(view.rows()).toHaveLength(200);
  });

  it("marks the playing track only once its row is drawn", async () => {
    const tracks = list(500);
    const current = { uri: tracks[300].uri, queue: tracks, index: 300 };
    const view = await mount({ tracks, current, playAll() {} });
    const marked = () => view.rows().filter((r) => propsOf(r)["aria-current"]).map(view.title);
    expect(marked()).toEqual([]);
    await view.press();
    expect(marked()).toEqual(["Track t300"]);
  });

  it("keeps a track in view when it is moved past the last drawn row", async () => {
    const tracks = list(500);
    const onMove = vi.fn();
    const view = await mount({ tracks, playAll() {}, onMove });
    const down = all(view.rows()[199]).find((e) => e.nodeName === "BUTTON" && propsOf(e).title === "Descendre")!;
    await view.click(down);
    expect(onMove).toHaveBeenCalledWith(199, 200);
    const moved = [...tracks];
    moved.splice(200, 0, ...moved.splice(199, 1));
    await view.render({ tracks: moved, playAll() {}, onMove });
    expect(view.rows()).toHaveLength(201);
    expect(view.title(view.rows()[200])).toBe("Track t199");
  });

  it("gives the focus of the vanishing button to the first new row", async () => {
    const view = await mount({ tracks: list(300), playAll() {} });
    view.more()!.focus();
    await view.press();
    expect(view.more()).toBeUndefined();
    expect(doc.activeElement).toBe(view.rows()[200].querySelector());
  });
});
