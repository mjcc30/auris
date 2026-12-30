// #1110: a smart playlist becomes a normal one, with the songs on display.
// The repository has no DOM library: just enough DOM for react-dom to mount the
// page; a click calls the React handler of the node. The track table is replaced
// by a stub that notes what it was given.

import { act } from "react";
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import { type Playlist, type Track } from "../api";
import { clearCache } from "../pageCache";

const table = vi.hoisted(() => ({ props: null as null | { tracks: { id: string }[]; onMove?: unknown } }));
vi.mock("../components/TrackTable", () => ({ TrackTable: (props: typeof table.props) => { table.props = props; return null; } }));

import { Playlists } from "./Playlists";

class El {
  childNodes: El[] = [];
  parentNode: El | null = null;
  style = { setProperty() {} };
  constructor(readonly nodeType: number, readonly nodeName: string, public nodeValue = "") {}
  get tagName() { return this.nodeName; }
  get ownerDocument() { return doc; }
  get namespaceURI() { return "http://www.w3.org/1999/xhtml"; }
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
  setAttribute() {}
  removeAttribute() {}
  addEventListener() {}
  removeEventListener() {}
}
const doc = Object.assign(new El(9, "#document"), {
  activeElement: null,
  querySelector: () => null,
  createElement: (name: string) => new El(1, name.toUpperCase()),
  createElementNS: (_ns: string, name: string) => new El(1, name),
  createTextNode: (text: string) => new El(3, "#text", text),
});
const all = (el: El): El[] => [el, ...el.childNodes.flatMap(all)];
const propsOf = (el: El) => Object.entries(el).find(([k]) => k.startsWith("__reactProps$"))?.[1] as { className?: string; onClick?: () => void } | undefined;

const confirm = vi.fn();
let createRoot: typeof import("react-dom/client").createRoot;
beforeAll(async () => {
  vi.stubGlobal("window", { document: doc, HTMLIFrameElement: class {}, addEventListener() {}, removeEventListener() {}, confirm });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  ({ createRoot } = await import("react-dom/client"));
});
afterAll(() => { vi.unstubAllGlobals(); });

// The server: a playlist created smart holds no songs of its own.
let playlist: Playlist;
let found: string[];
let refusal: string | null;
let patches: unknown[];
beforeEach(() => {
  clearCache();
  confirm.mockReset().mockReturnValue(true);
  playlist = { id: "p1", name: "Jazz", track_ids: [], created_at: 1, rules: { match_all: true, rules: [{ field: "genre", op: "eq", value: "Jazz" }] } };
  found = ["t3", "t1", "t2"];
  refusal = null;
  patches = [];
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
    if (init?.method === "PATCH") {
      const patch = JSON.parse(String(init.body)) as Partial<Playlist>;
      patches.push(patch);
      if (refusal) return json({ error: refusal }, 500);
      playlist = { ...playlist, ...patch };
      return json(playlist);
    }
    if (url.endsWith("/api/playlists")) return json([playlist]);
    return json({ playlist, tracks: (playlist.rules ? found : playlist.track_ids).map((id) => ({ id }) as Track) });
  });
});

/** Opens the page of the playlist. */
async function openPlaylist() {
  const said: string[] = [];
  const say = (m: string) => { said.push(m); };
  const run = async (fn: () => Promise<unknown>, ok?: string) => {
    try { await fn(); if (ok) say(ok); } catch (e) { say((e as Error).message); }
  };
  const host = new El(1, "DIV");
  const root = createRoot(host as unknown as Element);
  await act(async () => root.render(<Playlists act={run} say={say} playAll={() => {}} />));
  const button = (text: string) => all(host).find((e) => e.nodeName === "BUTTON" && e.textContent.includes(text));
  const click = (el: El) => act(async () => { propsOf(el)!.onClick!(); });
  await click(all(host).find((e) => propsOf(e)?.className === "card")!);
  return {
    said, button, text: () => host.textContent,
    convert: () => click(button("Convertir en liste normale")!),
    back: () => click(button("Retour")!),
  };
}

describe("a smart playlist becomes a normal one (#1110)", () => {
  it("sends the songs on display with the end of the rules, and shows a normal playlist", async () => {
    const page = await openPlaylist();
    expect(page.text()).toContain("SMART");
    expect(table.props!.onMove).toBeUndefined();

    await page.convert();
    expect(confirm).toHaveBeenCalledOnce();
    expect(confirm.mock.calls[0][0]).toMatch(/« Jazz ».*règles seront perdues définitivement.*ne se mettra plus à jour/);
    expect(patches).toEqual([{ rules: null, track_ids: ["t3", "t1", "t2"] }]);
    expect(page.text()).not.toContain("SMART");
    expect(page.button("Modifier les règles")).toBeUndefined();
    expect(page.button("Convertir en liste normale")).toBeUndefined();
    expect(table.props!.tracks.map((x) => x.id)).toEqual(["t3", "t1", "t2"]);
    expect(table.props!.onMove).toBeTypeOf("function");
    expect(page.said).toEqual(["« Jazz » est maintenant une liste normale"]);

    await page.back();
    expect(page.text()).toContain("Jazz");
    expect(page.text()).not.toContain("SMART");
  });

  it("changes nothing when the confirmation is refused", async () => {
    confirm.mockReturnValue(false);
    const page = await openPlaylist();
    await page.convert();
    expect(confirm).toHaveBeenCalledOnce();
    expect(patches).toEqual([]);
    expect(page.text()).toContain("SMART");
    expect(page.said).toEqual([]);
  });

  it("says a failed request and keeps the smart playlist on display", async () => {
    refusal = "disk full";
    const page = await openPlaylist();
    await page.convert();
    expect(patches).toHaveLength(1);
    expect(page.said).toHaveLength(1);
    expect(page.said[0]).toContain("disk full");
    expect(page.text()).toContain("SMART");
    expect(page.button("Modifier les règles")).toBeDefined();
    expect(table.props!.tracks.map((x) => x.id)).toEqual(["t3", "t1", "t2"]);
  });

  it("converts an empty smart playlist", async () => {
    found = [];
    const page = await openPlaylist();
    await page.convert();
    expect(patches).toEqual([{ rules: null, track_ids: [] }]);
    expect(page.text()).not.toContain("SMART");
  });

  it("is not offered on a normal playlist", async () => {
    playlist = { ...playlist, rules: null, track_ids: ["t1"] };
    const page = await openPlaylist();
    expect(page.button("Supprimer")).toBeDefined();
    expect(page.button("Convertir en liste normale")).toBeUndefined();
  });
});
