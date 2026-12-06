#!/usr/bin/env python3
"""Bundle budget — premier écran (#177).

Mesure le poids du premier écran (assets référencés par dist/index.html :
JS + CSS initial, gzip) et échoue si le budget est dépassé.

Usage : python3 tools/bundle-budget.py [--dir ui/dist] [--budget 250000]

Le budget par défaut est 250 000 octets gzip au total (JS + CSS initial),
aligné sur la cible Nova (~209 Ko). Les vues sont des chunks lazy
(React.lazy, voir ui/src/App.tsx) et ne comptent pas dans le premier écran.
"""

import argparse
import gzip
import re
import sys
from pathlib import Path

DEFAULT_BUDGET = 250_000  # octets gzip, JS+CSS initial


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--dir", default="ui/dist")
    ap.add_argument("--budget", type=int, default=DEFAULT_BUDGET)
    args = ap.parse_args()

    dist = Path(args.dir)
    index = dist / "index.html"
    if not index.exists():
        print(f"bundle-budget: {index} introuvable (npm run build d'abord ?)", file=sys.stderr)
        return 2
    html = index.read_text(encoding="utf-8")
    assets = set(re.findall(r'(?:src|href)="(/assets/[^"]+)"', html))
    if not assets:
        print("bundle-budget: aucun asset /assets/ référencé dans index.html", file=sys.stderr)
        return 2

    total_raw = 0
    total_gz = 0
    print("bundle-budget — premier écran (#177) :")
    for a in sorted(assets):
        f = dist / a.lstrip("/")
        if not f.exists():
            print(f"  MISSING {a}", file=sys.stderr)
            return 2
        raw = f.read_bytes()
        gz = gzip.compress(raw, 6)
        total_raw += len(raw)
        total_gz += len(gz)
        print(f"  {a}: {len(raw):>9,} o   {len(gz):>9,} o gzip")
    print(f"  TOTAL initial: {total_raw:,} o   {total_gz:,} o gzip   (budget {args.budget:,} o gzip)")
    if total_gz > args.budget:
        print(f"bundle-budget: FAIL {total_gz:,} > {args.budget:,} o gzip", file=sys.stderr)
        return 1
    print(f"bundle-budget: OK ({total_gz:,} <= {args.budget:,} o gzip)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
