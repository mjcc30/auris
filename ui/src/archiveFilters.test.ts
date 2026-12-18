import { describe, expect, it } from "vitest";

import { archiveFiltersActive, archiveParams, NO_ARCHIVE_FILTERS } from "./archiveFilters";

describe("archiveFilters (#755)", () => {
  it("sends only the filled filters, the default sort included", () => {
    expect(archiveParams(NO_ARCHIVE_FILTERS)).toEqual({ sort: "downloads" });
    expect(archiveParams({ ...NO_ARCHIVE_FILTERS, collection: "etree", yearFrom: "1975", creator: " Grateful Dead " }))
      .toEqual({ collection: "etree", year_from: "1975", creator: "Grateful Dead", sort: "downloads" });
  });

  it("is active as soon as a filter or the sort changes", () => {
    expect(archiveFiltersActive(NO_ARCHIVE_FILTERS)).toBe(false);
    expect(archiveFiltersActive({ ...NO_ARCHIVE_FILTERS, format: "flac" })).toBe(true);
    expect(archiveFiltersActive({ ...NO_ARCHIVE_FILTERS, sort: "date" })).toBe(true);
  });
});
