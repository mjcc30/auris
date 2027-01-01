// #1205 — the bar under the page header: its place, and the buttons of the list it would cover.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { underHeader } from "./underHeader";

// No DOM and no layout here: only what underHeader reads of the page is faked.
class FakeElement {
  offsetHeight = 0;
  parentElement: FakeElement | null = null;
  inside: FakeElement[] = [];
  found: Record<string, FakeElement> = {};
  vars: Record<string, string> = {};
  style = {
    scrollMarginTop: "",
    setProperty: (name: string, value: string) => {
      this.vars[name] = value;
    },
  };
  /** false for a focus given by a click: no `:focus-visible`. */
  keyboard = true;
  /** The scroll margin in force at each scroll. */
  scrolls: string[] = [];
  listeners = new Map<string, Set<(event: { target: FakeElement }) => void>>();

  matches = (selector: string) => selector === ":focus-visible" && this.keyboard;
  scrollIntoView = () => {
    this.scrolls.push(this.style.scrollMarginTop);
  };
  contains = (other: FakeElement) => other === this || this.inside.includes(other);
  closest = (selector: string) => this.found[selector] ?? null;
  querySelector = (selector: string) => this.found[selector] ?? null;
  addEventListener = (type: string, listener: (event: { target: FakeElement }) => void) => {
    this.listeners.set(type, (this.listeners.get(type) ?? new Set()).add(listener));
  };
  removeEventListener = (type: string, listener: (event: { target: FakeElement }) => void) => {
    this.listeners.get(type)?.delete(listener);
  };
}

const observers = new Set<FakeResizeObserver>();

class FakeResizeObserver {
  watched: FakeElement[] = [];
  constructor(readonly callback: () => void) {
    observers.add(this);
  }
  observe(element: FakeElement) {
    this.watched.push(element);
  }
  disconnect() {
    this.watched = [];
  }
}

let page: FakeElement;
let header: FakeElement;
let bar: FakeElement;
let barButton: FakeElement;
let listButton: FakeElement;

const attach = (element: FakeElement | null) => underHeader(element as unknown as HTMLElement | null);

function resizeHeader(height: number) {
  header.offsetHeight = height;
  for (const o of observers) if (o.watched.includes(header)) o.callback();
}

function focus(target: FakeElement) {
  for (const listener of page.listeners.get("focusin") ?? []) listener({ target });
}

beforeEach(() => {
  observers.clear();
  [page, header, bar, barButton, listButton] = Array.from({ length: 5 }, () => new FakeElement());
  const content = new FakeElement();
  content.found[".topbar"] = header;
  header.offsetHeight = 64;
  bar.offsetHeight = 48;
  bar.parentElement = page;
  bar.found[".content"] = content;
  bar.inside = [barButton];

  vi.stubGlobal("HTMLElement", FakeElement);
  vi.stubGlobal("ResizeObserver", FakeResizeObserver);
  // shell.css: `top: calc(var(--header-h) - 1px)`.
  vi.stubGlobal("getComputedStyle", (e: FakeElement) => ({ top: `${parseFloat(e.vars["--header-h"]) - 1}px` }));
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("underHeader (#1198)", () => {
  it("gives the bar the height of the header, and follows it", () => {
    attach(bar);
    expect(bar.vars["--header-h"]).toBe("64px");

    resizeHeader(112);
    expect(bar.vars["--header-h"]).toBe("112px");
  });

  it("scrolls a list button reached with the keyboard below the bar, then lets go", () => {
    attach(bar);
    focus(listButton);

    expect(listButton.scrolls).toEqual(["111px"]); // bar top (63) + bar height (48)
    expect(listButton.style.scrollMarginTop).toBe("");
  });

  it("does not scroll for a button of the bar", () => {
    attach(bar);
    focus(barButton);

    expect(barButton.scrolls).toEqual([]);
  });

  it("does not scroll for a click", () => {
    attach(bar);
    listButton.keyboard = false;
    focus(listButton);

    expect(listButton.scrolls).toEqual([]);
  });

  it("does nothing without a bar", () => {
    expect(attach(null)).toBeUndefined();
  });

  it("does nothing without a header", () => {
    bar.found = {};

    expect(attach(bar)).toBeUndefined();
    focus(listButton);
    expect(listButton.scrolls).toEqual([]);
  });

  it("stops following the focus and the header once cleaned up", () => {
    attach(bar)?.();
    focus(listButton);
    resizeHeader(112);

    expect(listButton.scrolls).toEqual([]);
    expect(bar.vars["--header-h"]).toBe("64px");
  });
});
