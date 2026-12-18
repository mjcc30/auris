import { describe, expect, it } from "vitest";

import { NO_ARCHIVE_FILTERS } from "./archiveFilters";
import { resumeSearch, saveSearch, takeSearch, type SearchSnapshot } from "./searchResume";

const snap: SearchSnapshot = { q: "metallica", src: "mock-archive", cat: "all", sort: "pertinence", fmt: "all", ia: { ...NO_ARCHIVE_FILTERS, collection: "etree" }, results: null, expanded: {}, scrollTop: 120 };

describe("searchResume (#671)", () => {
  it("restores the saved search once, only after a return from Browse", () => {
    saveSearch(snap);
    expect(takeSearch()).toBeNull(); // plain visit of Search: fresh page
    resumeSearch();
    expect(takeSearch()).toEqual(snap);
    expect(takeSearch()).toBeNull(); // consumed
  });
});
