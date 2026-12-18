// #755: advanced search filters of archive.org (pure, tested). The server
// validates every value again before it reaches the Lucene query.

export type ArchiveFilters = {
  collection: string;
  yearFrom: string;
  yearTo: string;
  creator: string;
  format: string;
  sort: string;
};

export const NO_ARCHIVE_FILTERS: ArchiveFilters = { collection: "", yearFrom: "", yearTo: "", creator: "", format: "", sort: "downloads" };

export const ARCHIVE_COLLECTIONS = ["etree", "78rpm", "audio_music", "hifidelity"];
export const ARCHIVE_FORMATS = ["flac", "mp3", "dsf", "dff"];
export const ARCHIVE_SORT_LABEL: Record<string, string> = {
  relevance: "Pertinence", downloads: "Téléchargements", date: "Date", title: "Titre A→Z",
};
export const ARCHIVE_SORTS = Object.keys(ARCHIVE_SORT_LABEL);

/// Query-string parameters of the active filters (empty ones are left out).
export function archiveParams(f: ArchiveFilters): Record<string, string> {
  const entries: [string, string][] = [
    ["collection", f.collection], ["year_from", f.yearFrom], ["year_to", f.yearTo],
    ["creator", f.creator.trim()], ["format", f.format], ["sort", f.sort],
  ];
  return Object.fromEntries(entries.filter(([, v]) => v !== ""));
}

/// True when a filter differs from the default (to offer a reset).
export function archiveFiltersActive(f: ArchiveFilters): boolean {
  return Object.entries(archiveParams(f)).some(([k, v]) => k !== "sort" || v !== NO_ARCHIVE_FILTERS.sort);
}
