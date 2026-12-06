// Tests unitaires du filtrage du catalogue de plugins (#154).

import { describe, expect, it } from "vitest";

import type { CatalogEntry } from "./api";
import { categoryLabelKey, filterCatalog, presentCategories } from "./pluginCatalog";

function entry(id: string, category: string, extra: Partial<CatalogEntry> = {}): CatalogEntry {
  return {
    id,
    name: `Plugin ${id}`,
    version: "1.0.0",
    category,
    authors: ["Alice"],
    license: "AGPL-3.0-only",
    homepage: null,
    description: null,
    min_auris: null,
    asset_url: `https://x/${id}.zip`,
    sha256: "a".repeat(64),
    bin: id,
    manifest_url: null,
    ...extra,
  };
}

const ENTRIES = [
  entry("qobuz", "source", { description: "Source Qobuz (abonnement)" }),
  entry("lyrics", "metadata", { description: "Paroles synchronisées" }),
  entry("chromecast", "output"),
  entry("custom-ui", "ui", { authors: ["Bob", "Alice"] }),
];

describe("filterCatalog (#154)", () => {
  it("sans filtre renvoie tout", () => {
    expect(filterCatalog(ENTRIES, "", "")).toHaveLength(4);
  });

  it("recherche insensible à la casse sur nom/description/auteurs/licence/id", () => {
    expect(filterCatalog(ENTRIES, "QOBUZ", "")).toHaveLength(1);
    expect(filterCatalog(ENTRIES, "paroles", "")).toHaveLength(1);
    expect(filterCatalog(ENTRIES, "bob", "")).toHaveLength(1);
    expect(filterCatalog(ENTRIES, "agpl", "")).toHaveLength(4);
    expect(filterCatalog(ENTRIES, "custom", "")).toHaveLength(1);
  });

  it("filtre par catégorie", () => {
    expect(filterCatalog(ENTRIES, "", "source")).toHaveLength(1);
    expect(filterCatalog(ENTRIES, "", "ui")).toHaveLength(1);
    expect(filterCatalog(ENTRIES, "", "output").map((e) => e.id)).toEqual(["chromecast"]);
  });

  it("combine recherche + catégorie", () => {
    expect(filterCatalog(ENTRIES, "plugin", "metadata")).toHaveLength(1);
    expect(filterCatalog(ENTRIES, "qobuz", "ui")).toHaveLength(0);
  });

  it("recherche sans résultat", () => {
    expect(filterCatalog(ENTRIES, "zzzz", "")).toHaveLength(0);
  });
});

describe("presentCategories (#154)", () => {
  it("renvoie les catégories présentes, ordre canonique d'abord", () => {
    expect(presentCategories(ENTRIES)).toEqual(["source", "output", "metadata", "ui"]);
    expect(presentCategories([entry("a", "ui"), entry("b", "weird")])).toEqual(["ui", "weird"]);
  });
});

describe("categoryLabelKey (#154)", () => {
  it("libellés connus + repli sur la catégorie brute", () => {
    expect(categoryLabelKey("source")).toBe("Source");
    expect(categoryLabelKey("ui")).toBe("Interface");
    expect(categoryLabelKey("autre")).toBe("autre");
  });
});
