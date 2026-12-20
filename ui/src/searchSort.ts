/// Helpers purs de la page Recherche v2 (#477) : compteurs par catégorie,
/// tri des résultats, filtre de format. Testés dans searchSort.test.ts.

import { fmtTime, type Album, type BrowseEntry, type Artist, type Playlist, type RadioEntry, type SearchResults, type Source, type Track } from "./api";
import { t } from "./i18n";
import { sourceBadge, sourceIdFromUri } from "./sources";

export type SearchCat = "all" | "tracks" | "albums" | "artists" | "playlists" | "radios" | "sources";
export type SortKey = "pertinence" | "titre" | "artiste" | "duree";

/** Ordre d'affichage des chips de catégories. */
export const CATS: SearchCat[] = ["all", "tracks", "albums", "artists", "playlists", "radios", "sources"];

/** Libellés i18n des catégories (clés existantes). */
export const CAT_LABEL: Record<Exclude<SearchCat, "all">, string> = {
  tracks: "Titres",
  albums: "Albums",
  artists: "Artistes",
  playlists: "Listes de lecture",
  radios: "Radios",
  sources: "Sources externes",
};

export interface Triple {
  titre: string;
  artiste: string;
  duree: number;
}

type GroupItem = Track | Album | Artist | Playlist | RadioEntry | BrowseEntry;

export function totalOf(r: SearchResults): number {
  return (
    r.tracks.total + r.albums.total + r.artists.total + r.playlists.total +
    (r.radios?.total ?? 0) + (r.sources?.total ?? 0)
  );
}

export function catTotal(r: SearchResults, cat: SearchCat): number {
  if (cat === "all") return totalOf(r);
  return r[cat]?.total ?? 0;
}

/// Catégorie demandée si son groupe est non vide, sinon « all ». Évite d'afficher
/// une catégorie vide après un changement de filtre source.
export function effectiveCat(r: SearchResults, cat: SearchCat): SearchCat {
  if (cat !== "all" && (r[cat]?.total ?? 0) === 0) return "all";
  return cat;
}

/// Projette un item de n'importe quel groupe vers les clés de tri.
export function toTriple(cat: Exclude<SearchCat, "all">, item: GroupItem): Triple {
  switch (cat) {
    case "tracks": {
      const t = item as Track;
      return { titre: t.title, artiste: t.artist, duree: t.duration_secs ?? 0 };
    }
    case "albums": {
      const a = item as Album;
      return { titre: a.title, artiste: a.artist, duree: a.duration_secs };
    }
    default: {
      const n = (item as { name: string }).name;
      return { titre: n, artiste: "", duree: 0 };
    }
  }
}

/// Tri d'un groupe. « pertinence » = ordre renvoyé par le backend (stable).
export function sortBy<T>(items: readonly T[], sort: SortKey, triple: (x: T) => Triple): T[] {
  const copy = [...items];
  if (sort === "pertinence") return copy;
  copy.sort((a, b) => {
    const ta = triple(a);
    const tb = triple(b);
    if (sort === "titre") return ta.titre.localeCompare(tb.titre, "fr");
    if (sort === "artiste") {
      return ta.artiste.localeCompare(tb.artiste, "fr") || ta.titre.localeCompare(tb.titre, "fr");
    }
    return tb.duree - ta.duree; // duree : décroissante
  });
  return copy;
}

/// Formats présents dans un jeu de pistes (kinds uniques triés), pour le filtre.
export function trackFormats(tracks: readonly Track[]): string[] {
  const kinds = new Set<string>();
  for (const t of tracks) if (t.format?.kind) kinds.add(t.format.kind);
  return [...kinds].sort();
}

/// Filtre de format ; "all" (ou vide) = tout. Ne touche pas l'ordre.
export function filterFormat<T extends { format: { kind: string } | null }>(items: readonly T[], fmt: string): T[] {
  if (!fmt || fmt === "all") return [...items];
  return items.filter((x) => x.format?.kind === fmt);
}

/// Réécrit une URI de navigation avec une query `?format=…` (fmt vide = query
/// retirée). Utilisé par Parcourir pour filtrer les fichiers d'un item
/// archive.org côté backend (#551/#552).
export function withFormatQuery(uri: string, fmt: string): string {
  const base = uri.split("?")[0];
  return fmt ? `${base}?format=${encodeURIComponent(fmt)}` : base;
}

/// Valeur de chip de format d'un nom de fichier : extension en minuscules,
/// avec le groupe « dsf-dff » pour .dsf/.dff (#552).
export function extFmtOf(name: string): string {
  const m = /\.([a-z0-9]+)$/i.exec(name);
  const ext = m ? m[1].toLowerCase() : "";
  if (ext === "dsf" || ext === "dff") return "dsf-dff";
  return ext;
}

export interface SourceGroup {
  id: string;
  name: string;
  icon: string;
  items: BrowseEntry[];
}

/// Groups external search entries by source id, keeping first-seen source order
/// and the caller's item order within each group (#767).
export function groupEntriesBySource(entries: readonly BrowseEntry[], sources: readonly Source[]): SourceGroup[] {
  const map = new Map<string, SourceGroup>();
  const groups: SourceGroup[] = [];
  for (const e of entries) {
    const badge = sourceBadge(sourceIdFromUri(e.uri), sources);
    const id = badge?.id ?? "";
    let g = map.get(id);
    if (!g) {
      g = { id, name: badge?.name ?? "", icon: badge?.icon ?? "folder", items: [] };
      map.set(id, g);
      groups.push(g);
    }
    g.items.push(e);
  }
  return groups;
}

/// Ligne d'un résultat « sources externes » (#833) : titre et sous-ligne depuis
/// les meta connues par la source (artiste · album · durée) quand présents,
/// sinon le nom de l'entrée et son type.
export function sourceRowLabel(e: BrowseEntry): { title: string; sub: string } {
  const m = e.meta ?? null;
  const title = m?.title || e.name;
  const parts = m
    ? [m.artist, m.album, m.duration_secs != null ? fmtTime(m.duration_secs) : null].filter((p): p is string => !!p)
    : [];
  const sub = parts.length ? parts.join(" · ") : e.is_dir ? "" : t("Piste");
  return { title, sub };
}
