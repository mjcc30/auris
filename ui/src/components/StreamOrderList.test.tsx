// #844 — reorderable list of the sources searched for a remote track.
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { moveInOrder, StreamOrderList } from "./StreamOrderList";

const DEFAULT = ["qobuz", "tidal", "archive", "youtube"];

describe("moveInOrder (#844)", () => {
  it("moves an entry up and down", () => {
    expect(moveInOrder(DEFAULT, 2, -1)).toEqual(["qobuz", "archive", "tidal", "youtube"]);
    expect(moveInOrder(DEFAULT, 0, 1)).toEqual(["tidal", "qobuz", "archive", "youtube"]);
  });
  it("ignores a move out of bounds", () => {
    expect(moveInOrder(DEFAULT, 0, -1)).toBe(DEFAULT);
    expect(moveInOrder(DEFAULT, 3, 1)).toBe(DEFAULT);
  });
});

describe("StreamOrderList (#844)", () => {
  it("lists the sources in order, first cannot go up, last cannot go down", () => {
    const html = renderToStaticMarkup(<StreamOrderList order={DEFAULT} onChange={() => {}} />);
    expect(html.indexOf("Qobuz")).toBeLessThan(html.indexOf("archive.org"));
    expect(html.indexOf("archive.org")).toBeLessThan(html.indexOf("YouTube"));
    expect((html.match(/disabled/g) ?? []).length).toBe(2);
  });
});
