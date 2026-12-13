// Breadcrumb model for the Browse view (#317): the crumbs mirror the real
// tree of the current source — all-sources root -> source root -> folders.

export type CrumbSeg = { name: string; uri: string };

export type BreadcrumbInput = {
  allRoot: boolean;
  /** Already-translated label of the all-sources root ("Toutes les sources"). */
  rootLabel: string;
  /** Label of the current source (its configured name), null at all-root. */
  sourceLabel: string | null;
  /** Icon name of the current source kind, null at all-root. */
  sourceIcon: string | null;
  path: CrumbSeg[];
};

export type Crumb = {
  id: string;
  label: string;
  icon: "home" | "source" | null;
  /** Concrete icon name when `icon` is set ("home" or the source kind icon). */
  iconName: string | null;
  /** #475 : root crumb renders as the home icon only (label kept for title/aria-label). */
  iconOnly?: boolean;
  active: boolean;
};

// Pure: builds the crumb list. `all` -> all sources, `src` -> source root,
// `seg-<i>` -> i-th folder of the path. The last crumb is active.
export function breadcrumbCrumbs(inp: BreadcrumbInput): Crumb[] {
  const crumbs: Crumb[] = [
    { id: "all", label: inp.rootLabel, icon: "home", iconName: "home", iconOnly: true, active: false },
  ];
  if (!inp.allRoot && inp.sourceLabel) {
    crumbs.push({
      id: "src",
      label: inp.sourceLabel,
      icon: "source",
      iconName: inp.sourceIcon ?? "server",
      active: false,
    });
  }
  inp.path.forEach((seg, i) => {
    crumbs.push({
      id: `seg-${i}`,
      label: seg.name,
      icon: null,
      iconName: null,
      active: false,
    });
  });
  if (crumbs.length > 0) crumbs[crumbs.length - 1].active = true;
  return crumbs;
}

// #507 — push a folder segment onto the browse path. Pure: returns the same
// array when the uri is already in the path, so repeated clicks on a card while
// the listing is still loading cannot stack duplicate crumbs (… › Pistes › Pistes).
export function pushCrumbSeg(path: CrumbSeg[], seg: CrumbSeg): CrumbSeg[] {
  return path.some((s) => s.uri === seg.uri) ? path : [...path, seg];
}

// Maps a crumb id back to a navigation action target:
// "all" -> all sources, "src" -> source root, "seg-<i>" -> path depth i+1.
export function crumbDepth(id: string, pathLength: number): number {
  if (id === "all") return -1;
  if (id === "src") return 0;
  const m = /^seg-(\d+)$/.exec(id);
  if (m) return Math.min(parseInt(m[1], 10) + 1, pathLength);
  return 0;
}
