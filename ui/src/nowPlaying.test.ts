// Which row of a track list is the playing one (#903).
import { describe, expect, it } from "vitest";
import { type PlayerState, type Track } from "./api";
import { nowPlaying, playingProps, playingRow } from "./nowPlaying";
import { readStyles } from "./styles/readStyles";

const track = (uri: string) => ({ id: uri, uri }) as Track;
const state = (over: Partial<PlayerState>) =>
  ({ status: "playing", current: track("b"), queue: [track("a"), track("b")], queue_index: 1, ...over }) as PlayerState;
const at = (uris: string[], queue: string[], index: number | null) =>
  playingRow(uris, { uri: queue[index ?? 0], queue: queue.map(track), index });

describe("nowPlaying", () => {
  it("is the current track's uri while playing or paused", () => {
    expect(nowPlaying(state({}))?.uri).toBe("b");
    expect(nowPlaying(state({ status: "paused" }))?.uri).toBe("b");
  });

  it("is nothing while stopped, before the first state, or without a track", () => {
    expect(nowPlaying(state({ status: "stopped" }))).toBeNull();
    expect(nowPlaying(null)).toBeNull();
    expect(nowPlaying(state({ current: null }))).toBeNull();
  });
});

describe("playingRow", () => {
  it("matches the uri, whatever id the server gave the queued copy", () => {
    const np = nowPlaying(state({ current: { id: "another-id", uri: "b" } as Track }));
    expect(playingRow(["a", "b", "c"], np)).toBe(1);
  });

  it("marks nothing when the list does not hold the track, or nothing plays", () => {
    expect(playingRow(["a", "c"], nowPlaying(state({})))).toBe(-1);
    expect(playingRow(["a", "b"], null)).toBe(-1);
    expect(playingRow(["a", "b"], undefined)).toBe(-1);
  });

  it("same track twice: the occurrence the queued tail of the list points at", () => {
    const list = ["a", "b", "a", "c"];
    expect(at(list, list, 0)).toBe(0);
    expect(at(list, list, 2)).toBe(2);
    // a click on the third row queues the list from there
    expect(at(list, ["a", "c"], 0)).toBe(2);
  });

  it("same track twice, a queue that is not this list: the first one", () => {
    const list = ["a", "b", "a", "c"];
    expect(at(list, ["a"], 0)).toBe(0);
    expect(at(list, ["x", "a"], 1)).toBe(0);
    expect(at(list, [...list, "d"], 2)).toBe(0);
    expect(playingRow(list, { uri: "a", queue: [], index: null })).toBe(0);
  });
});

describe("playingProps", () => {
  it("sets the class and aria-current together", () => {
    expect(playingProps(true)).toEqual({ className: "playing", "aria-current": "true" });
    expect(playingProps(true, "link")).toEqual({ className: "link playing", "aria-current": "true" });
    expect(playingProps(false, "link")).toEqual({ className: "link", "aria-current": undefined });
  });
});

describe("playing row style (#903)", () => {
  const css = readStyles().replace(/\/\*[\s\S]*?\*\//g, "");
  const rule = (selector: string) =>
    [...css.matchAll(/([^{}]+)\{([^}]*)\}/g)]
      .filter(([, selectors]) => selectors.split(",").some((s) => s.trim() === selector))
      .map(([, , body]) => body)
      .join(";");

  it("block lists take the colour, ground and left bar of the table row, hovered too", () => {
    for (const list of [".browse-row", ".card", ".stat-row"]) {
      for (const selector of [`${list}.playing`, `${list}.playing:hover`]) {
        expect(rule(selector), selector).toContain("color: var(--accent-ink)");
        expect(rule(selector), selector).toContain("color-mix(in srgb, var(--accent) 14%, transparent)");
        expect(rule(selector), selector).toContain("inset 3px 0 0 var(--accent)");
      }
    }
  });
});
