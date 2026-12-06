// Logique pure du catalogue de plugins communautaires (#154) — testée
// unitairement (les composants React ne sont pas couverts par vitest).

import type { CatalogEntry } from "./api";

/** Catégories affichables comme filtres (dans l'ordre) + libellé i18n. */
export const CATALOG_CATEGORIES = ["source", "output", "metadata", "ui"] as const;

/** Libellé i18n d'une catégorie de plugin (identique à la vue Installés). */
export function categoryLabelKey(c: string): string {
  switch (c) {
    case "source":
      return "Source";
    case "output":
      return "Sortie audio";
    case "metadata":
      return "Métadonnées";
    case "ui":
      return "Interface";
    default:
      return c;
  }
}

/**
 * Filtre les entrées du catalogue par recherche texte (id, nom, description,
 * auteurs, licence — insensible à la casse) et par catégorie ("" = toutes).
 */
export function filterCatalog(
    entries: CatalogEntry[],
    query: string,
    category: string,
): CatalogEntry[] {
    const q = query.trim().toLowerCase();
    return entries.filter((e) => {
      if (category && e.category !== category) return false;
      if (!q) return true;
      const hay = [e.id, e.name, e.description ?? "", e.license, ...e.authors]
        .join(" ")
        .toLowerCase();
      return hay.includes(q);
    });
}

/** Liste des catégories réellement présentes dans le catalogue (pour les chips). */
export function presentCategories(entries: CatalogEntry[]): string[] {
  const seen = new Set<string>();
  for (const e of entries) seen.add(e.category);
  const known = CATALOG_CATEGORIES.filter((c) => seen.has(c));
  const extra = [...seen].filter((c) => !(CATALOG_CATEGORIES as readonly string[]).includes(c));
  return [...known, ...extra];
}
