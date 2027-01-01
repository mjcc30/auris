// #1059: a picture has no address before it comes near the screen, so no browser
// can start its download. The counts per browser are in e2e/lazy-pictures-1059.spec.ts.
import { createRef } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BrowseEntry } from "../api";
import { BrowseCard, BrowseRow } from "./BrowseItems";
import { SmartImg } from "./SmartImg";

const folder: BrowseEntry = { name: "Folder", uri: "src://s/Folder/", is_dir: true, size: null, format: null, is_audio: false };
const item = {
  entry: folder, playing: false, allRoot: false, remoteCovers: false, icon: "folder", dot: "", label: "",
  handlers: createRef<never>(), locale: {}, folderCovers: true, tracks: { manyArtists: false, album: null },
};
const PICTURES = [
  ["SmartImg", <SmartImg local="/cover.jpg" icon="note" />],
  ["SmartImg on its fallback", <SmartImg local={null} fallback="/image.jpg" icon="note" />],
  ["BrowseCard", <BrowseCard {...item} />],
  ["BrowseRow", <BrowseRow {...item} />],
] as const;

afterEach(() => { vi.unstubAllGlobals(); });

describe("pictures wait for the screen (#1059)", () => {
  it.each(PICTURES)("%s is drawn without its address", (_name, element) => {
    vi.stubGlobal("IntersectionObserver", class {});
    const html = renderToStaticMarkup(element);
    expect(html).toContain("<img");
    expect(html).not.toContain("src=");
  });

  it.each(PICTURES)("%s has its address in a browser that cannot observe", (_name, element) => {
    expect(renderToStaticMarkup(element)).toMatch(/<img[^>]* src="\//);
  });
});
