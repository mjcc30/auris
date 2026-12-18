// #671: the last search, kept while an item opened from its results is browsed.

import type { SearchResults } from "./api";
import type { ArchiveFilters } from "./archiveFilters";
import type { SearchCat, SortKey } from "./searchSort";

export type SearchSnapshot = {
  q: string;
  src: string;
  cat: SearchCat;
  sort: SortKey;
  fmt: string;
  ia: ArchiveFilters;
  results: SearchResults | null;
  expanded: Record<string, boolean>;
  scrollTop: number;
};

let saved: SearchSnapshot | null = null;
let resume = false;

export function saveSearch(s: SearchSnapshot) {
  saved = s;
}

/// The next Search mount restores the saved search (return from Browse).
export function resumeSearch() {
  resume = true;
}

/// The snapshot to restore, once, and only after `resumeSearch`.
export function takeSearch(): SearchSnapshot | null {
  const s = resume ? saved : null;
  resume = false;
  return s;
}
