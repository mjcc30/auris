import { describe, expect, it } from "vitest";

import { breadcrumbCrumbs, crumbDepth, pushCrumbSeg } from "./breadcrumb";

describe("breadcrumbCrumbs (#317)", () => {
  it("racine toutes-sources : un seul crumb actif, icône home seule (#475 : iconOnly)", () => {
    const crumbs = breadcrumbCrumbs({
      allRoot: true,
      rootLabel: "Toutes les sources",
      sourceLabel: null,
      sourceIcon: null,
      path: [],
    });
    expect(crumbs).toHaveLength(1);
    expect(crumbs[0]).toEqual({
      id: "all",
      label: "Toutes les sources",
      icon: "home",
      iconName: "home",
      iconOnly: true,
      active: true,
    });
  });

  it("#475 : seul le crumb racine est iconOnly, les autres gardent leur label", () => {
    const crumbs = breadcrumbCrumbs({
      allRoot: false,
      rootLabel: "Toutes les sources",
      sourceLabel: "musique",
      sourceIcon: "server",
      path: [{ name: "rock", uri: "src://l/rock" }],
    });
    expect(crumbs[0].iconOnly).toBe(true);
    expect(crumbs[0].label).toBe("Toutes les sources"); // gardé pour title/aria-label
    expect(crumbs[1].iconOnly).toBeFalsy();
    expect(crumbs[2].iconOnly).toBeFalsy();
  });

  it("racine d'une source : home + nom de la source actif, pas de segment", () => {
    const crumbs = breadcrumbCrumbs({
      allRoot: false,
      rootLabel: "Toutes les sources",
      sourceLabel: "musique",
      sourceIcon: "server",
      path: [],
    });
    expect(crumbs.map((c) => c.id)).toEqual(["all", "src"]);
    expect(crumbs.map((c) => c.label)).toEqual(["Toutes les sources", "musique"]);
    expect(crumbs[1].icon).toBe("source");
    expect(crumbs[1].iconName).toBe("server");
    expect(crumbs[1].active).toBe(true);
    expect(crumbs[0].active).toBe(false);
  });

  it("arborescence réelle : home > source > dossiers de la source", () => {
    const crumbs = breadcrumbCrumbs({
      allRoot: false,
      rootLabel: "Toutes les sources",
      sourceLabel: "Deezer extraits 30s",
      sourceIcon: "note",
      path: [
        { name: "Top albums", uri: "src://dz/chart/albums" },
        { name: "Daft Punk — Discovery", uri: "src://dz/album/302127" },
      ],
    });
    expect(crumbs.map((c) => c.label)).toEqual([
      "Toutes les sources",
      "Deezer extraits 30s",
      "Top albums",
      "Daft Punk — Discovery",
    ]);
    expect(crumbs.map((c) => c.id)).toEqual(["all", "src", "seg-0", "seg-1"]);
    expect(crumbs.filter((c) => c.active)).toHaveLength(1);
    expect(crumbs[3].active).toBe(true);
    expect(crumbs[2].icon).toBeNull();
  });
});

describe("crumbDepth", () => {
  it("all -> -1, src -> 0, seg-i -> i+1 (borné à la profondeur)", () => {
    expect(crumbDepth("all", 3)).toBe(-1);
    expect(crumbDepth("src", 3)).toBe(0);
    expect(crumbDepth("seg-0", 3)).toBe(1);
    expect(crumbDepth("seg-2", 3)).toBe(3);
    expect(crumbDepth("seg-9", 3)).toBe(3);
    expect(crumbDepth("inconnu", 3)).toBe(0);
  });
});

describe("pushCrumbSeg (#507)", () => {
  it("ajoute un segment normal", () => {
    const p = [{ name: "Albums", uri: "src://t/album/" }];
    expect(pushCrumbSeg(p, { name: "Pistes", uri: "src://t/playlist/" })).toEqual([
      { name: "Albums", uri: "src://t/album/" },
      { name: "Pistes", uri: "src://t/playlist/" },
    ]);
  });

  it("ignore un segment dont l'uri est déjà dans le chemin (clics répétés sur la même card)", () => {
    const p = [{ name: "Pistes", uri: "src://t/playlist/" }];
    expect(pushCrumbSeg(p, { name: "Pistes", uri: "src://t/playlist/" })).toBe(p);
  });

  it("ignore aussi un uri déjà présent plus haut dans le chemin (liste périmée pendant le chargement)", () => {
    const p = [
      { name: "Favoris", uri: "src://t/fav/" },
      { name: "Pistes", uri: "src://t/playlist/" },
    ];
    expect(pushCrumbSeg(p, { name: "Favoris", uri: "src://t/fav/" })).toBe(p);
  });
});
