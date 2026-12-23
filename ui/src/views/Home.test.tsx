// #986: a genre or a decade opened from the home page, and Back.
// The repository has no DOM library: just enough DOM for react-dom to mount,
// update and unmount the view; a click calls the React handler of the node.

import { act } from "react";
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import { api, type Track } from "../api";

import { Home } from "./Home";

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
  setAttribute() {}
  removeAttribute() {}
  addEventListener() {}
  removeEventListener() {}
}
const doc = Object.assign(new El(9, "#document"), {
  createElement: (name: string) => new El(1, name.toUpperCase()),
  createElementNS: (_ns: string, name: string) => new El(1, name),
  createTextNode: (text: string) => new El(3, "#text", text),
  querySelector: () => null,
});

type Handlers = { onClick?: (e: unknown) => void };
const propsOf = (el: El) => Object.entries(el).find(([k]) => k.startsWith("__reactProps$"))?.[1] as Handlers | undefined;
const all = (el: El): El[] => [el, ...el.childNodes.flatMap(all)];

let createRoot: typeof import("react-dom/client").createRoot;
beforeAll(async () => {
  vi.stubGlobal("window", { document: doc, HTMLIFrameElement: class {}, addEventListener() {}, removeEventListener() {} });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  ({ createRoot } = await import("react-dom/client"));
});
afterAll(() => { vi.unstubAllGlobals(); });

const track = (id: string, title: string): Track => ({
  id, title, artist: "Artist", album: "Blue", album_artist: "Artist", duration_secs: 60,
  track_number: 1, disc_number: 1, year: 1991, genre: "Rap/Hip Hop", uri: `src://s/${id}.flac`, source_id: "s",
  format: null, size_bytes: null, has_cover: false,
});

beforeEach(() => {
  vi.restoreAllMocks();
  vi.spyOn(api, "albums").mockResolvedValue([{ id: "al1", title: "Blue", artist: "Artist", year: 1991, cover_track_id: null, track_count: 2 }] as never);
  vi.spyOn(api, "tracksPage").mockResolvedValue({ total: 0, items: [] });
  vi.spyOn(api, "artists").mockResolvedValue([]);
  vi.spyOn(api, "history").mockResolvedValue([]);
  vi.spyOn(api, "listenStats").mockResolvedValue({ total: 0, top_tracks: [], top_artists: [], top_albums: [] } as never);
  vi.spyOn(api, "facets").mockResolvedValue({
    genres: [{ name: "Rap/Hip Hop", track_count: 2, album_count: 1, cover_url: null }],
    decades: [{ decade: 1990, track_count: 2, album_count: 1, cover_url: null }],
  } as never);
});

async function mount() {
  const host = new El(1, "DIV");
  const root = createRoot(host as unknown as Element);
  await act(async () => {
    root.render(
      <Home state={null} sources={[]} health={{}} favs={{ tracks: [], albums: [], artists: [] }} onToggleFav={() => {}}
        playTrack={() => {}} playAll={() => {}} openSource={() => {}} openArtist={() => {}} openAlbum={() => {}}
        onStopFlow={() => {}} onNavigate={() => {}} />,
    );
  });
  /** Clicks the clickable element showing `text`. */
  const click = async (text: string) => {
    const el = all(host).find((e) => propsOf(e)?.onClick && e.textContent.includes(text));
    expect(el, `nothing to click with "${text}"`).toBeDefined();
    await act(async () => { propsOf(el!)!.onClick!({ stopPropagation() {} }); });
  };
  const headings = (tag: "H1" | "H2") => all(host).filter((e) => e.nodeName === tag).map((e) => e.textContent);
  return { click, headings, text: () => host.textContent, unmount: () => act(async () => root.unmount()) };
}

describe("Home: genre and decade views (#986)", () => {
  it.each([
    ["Rap/Hip Hop", "Rap/Hip Hop", ["Rap/Hip Hop", undefined]],
    ["Années 1990", "Années 1990", [undefined, 1990]],
  ])("opens %s and comes back", async (card, title, query) => {
    const tracks = vi.spyOn(api, "tracks").mockResolvedValue([track("a", "First"), track("b", "Second")]);
    const view = await mount();
    await view.click(card);
    expect(tracks).toHaveBeenCalledWith(...(query as [string | undefined, number | undefined]));
    expect(view.headings("H1")).toEqual([title]);
    expect(view.text()).toContain("1 album · 2 titres");
    expect(view.text()).toContain("Second");
    await view.click("Retour");
    expect(view.headings("H1")).toEqual([]);
    expect(view.headings("H2")).toContain("Genres");
    await view.click(card);
    expect(view.headings("H1")).toEqual([title]);
    await view.unmount();
  });

  it("says that the tracks could not be loaded", async () => {
    vi.spyOn(api, "tracks").mockRejectedValue(new Error("HTTP 500"));
    const view = await mount();
    await view.click("Rap/Hip Hop");
    expect(view.text()).toContain("Impossible de charger les titres : HTTP 500");
    expect(view.text()).not.toContain("0 titre");
    await view.click("Retour");
    expect(view.headings("H2")).toContain("Genres");
    await view.unmount();
  });
});
