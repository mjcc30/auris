#!/usr/bin/env python3
"""Ratchet for cargo-mutants mutation scores (#258).

Reads ``outcomes.json`` produced by ``cargo mutants`` (in ``<out>/outcomes.json``)
and compares the mutation score (caught / (caught + missed)) per package against
the committed baseline ``tools/mutants-baseline.json``. A package regresses when
its score drops more than ``--tolerance`` below the baseline. A scoped
(``--in-diff``) run is judged by the score of baseline + its mutants. On a full
workspace run (``--full``) the run's own score is compared, overall score too.

CI usage (check mode, fails on regression):

    python3 tools/mutants-ratchet.py --out mutants.out

Local usage (refresh the baseline after an accepted run):

    python3 tools/mutants-ratchet.py --out mutants.out --write
    python3 tools/mutants-ratchet.py --out run1/mutants.out --out run2/mutants.out --write
"""

import argparse
import json
import sys
from pathlib import Path

CAUGHT = "CaughtMutant"
MISSED = "MissedMutant"


def expand_out_dirs(paths: list) -> list:
    """Resolve each --out path to mutants.out dir(s).

    A path that directly contains ``outcomes.json`` is a mutants.out dir and is
    kept as-is. Otherwise (e.g. the ``reports/`` dir filled by
    download-artifact) it is scanned recursively: covers the per-artifact
    layout ``reports/<name>/outcomes.json`` (merge-multiple: false), the
    merged layout ``reports/outcomes.json`` (v7 default with a pattern) and
    the legacy ``reports/<name>/mutants.out/outcomes.json`` (#544).
    """
    expanded: list = []
    for p in paths:
        p = Path(p)
        # rglob covers the base dir itself (merged layout) and every nested
        # mutants.out (per-artifact / legacy layouts)
        found = (
            sorted({q.parent for q in p.rglob("outcomes.json") if q.is_file()})
            if p.is_dir()
            else []
        )
        expanded.extend(found if found else [p])  # nothing found: load_counts fails loudly
    return expanded


def load_counts(out_dir: Path) -> dict:
    """Return {package: {"caught": n, "missed": m, "other": k}} for one mutants.out dir."""
    outcomes_path = out_dir / "outcomes.json"
    if not outcomes_path.is_file():
        raise SystemExit(f"error: {outcomes_path} not found — run cargo mutants first")
    data = json.loads(outcomes_path.read_text(encoding="utf-8"))
    counts: dict = {}
    for outcome in data.get("outcomes", []):
        scenario = outcome.get("scenario")
        if not isinstance(scenario, dict) or "Mutant" not in scenario:
            continue  # Baseline scenario
        pkg = scenario["Mutant"].get("package", "?")
        bucket = counts.setdefault(pkg, {"caught": 0, "missed": 0, "other": 0})
        summary = outcome.get("summary")
        if summary == CAUGHT:
            bucket["caught"] += 1
        elif summary == MISSED:
            bucket["missed"] += 1
        else:  # Timeout, Unviable, build errors...
            bucket["other"] += 1
    return counts


def score(counts: dict) -> float:
    denom = counts["caught"] + counts["missed"]
    return 1.0 if denom == 0 else counts["caught"] / denom


def pct(x: float) -> str:
    return f"{100 * x:.1f}%"


def main() -> int:
    here = Path(__file__).resolve().parent
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", action="append", default=None,
                    help="mutants.out directory (repeatable for --write); default: mutants.out")
    ap.add_argument("--baseline", default=str(here / "mutants-baseline.json"),
                    help="baseline JSON file (default: tools/mutants-baseline.json)")
    ap.add_argument("--write", action="store_true",
                    help="write the baseline from the given run(s) and exit 0")
    ap.add_argument("--full", action="store_true",
                    help="the run covers the whole workspace: also check the overall score")
    ap.add_argument("--tolerance", type=float, default=0.005,
                    help="allowed score drop vs baseline (default: 0.005 = 0.5 pt)")
    args = ap.parse_args()

    out_paths = [Path(p) for p in (args.out or ["mutants.out"])]
    out_dirs = expand_out_dirs(out_paths)
    if args.out and not out_dirs:
        # artifacts missing entirely (upload/download failure) must be loud,
        # not mistaken for a "0 mutant in scope" pass (#544)
        raise SystemExit(
            f"error: no outcomes.json found under {', '.join(str(p) for p in out_paths)}"
            " — artifacts manquants ?"
        )
    merged: dict = {}
    for d in out_dirs:
        for pkg, counts in load_counts(d).items():
            bucket = merged.setdefault(pkg, {"caught": 0, "missed": 0, "other": 0})
            for k in bucket:
                bucket[k] += counts[k]
    if not merged:
        if args.out:
            print("0 mutant in scope (--in-diff, e.g. tests-only PR) — nothing to check, ratchet OK")
            return 0
        raise SystemExit("error: no mutant outcomes found")

    overall = {"caught": 0, "missed": 0, "other": 0}
    for counts in merged.values():
        for k in overall:
            overall[k] += counts[k]

    if args.write:
        baseline = {
            "version": 1,
            "note": "cargo-mutants score baseline (#258). Regenerate locally with: "
                    "python3 tools/mutants-ratchet.py --out <mutants.out>... --write",
            "overall": overall,
            "packages": {pkg: merged[pkg] for pkg in sorted(merged)},
        }
        Path(args.baseline).write_text(json.dumps(baseline, indent=2, sort_keys=False) + "\n",
                                       encoding="utf-8")
        print(f"baseline written to {args.baseline}")
    else:
        print(f"run: overall {pct(score(overall))} "
              f"({overall['caught']} caught / {overall['missed']} missed / {overall['other']} other)")
    for pkg in sorted(merged):
        c = merged[pkg]
        print(f"  {pkg}: {pct(score(c))} ({c['caught']} caught / {c['missed']} missed / {c['other']} other)")

    if args.write:
        return 0

    baseline_path = Path(args.baseline)
    if not baseline_path.is_file():
        print(f"error: baseline {baseline_path} missing — create it with --write", file=sys.stderr)
        return 2
    baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
    base_packages = baseline.get("packages", {})

    failures = []
    for pkg in sorted(merged):
        base = base_packages.get(pkg)
        if base is None:
            print(f"  {pkg}: no baseline entry yet (recorded only)")
            continue
        # A scoped (--in-diff) run only holds the PR's few mutants: judge their
        # effect on the package score (one survivor alone would read as 0 %).
        run = merged[pkg] if args.full else {k: base[k] + merged[pkg][k] for k in ("caught", "missed")}
        run_s, base_s = score(run), score(base)
        if run_s < base_s - args.tolerance:
            label = "score" if args.full else "score with this diff"
            failures.append(f"{pkg}: {label} {pct(run_s)} < baseline {pct(base_s)}")
    if args.full:
        base_overall = baseline.get("overall")
        if base_overall:
            run_s, base_s = score(overall), score(base_overall)
            if run_s < base_s - args.tolerance:
                failures.append(f"overall: score {pct(run_s)} < baseline {pct(base_s)}")

    if failures:
        print("MUTATION SCORE REGRESSION (#258):", file=sys.stderr)
        for f in failures:
            print(f"  - {f}", file=sys.stderr)
        print("If this drop is intended, refresh the baseline locally: "
              "python3 tools/mutants-ratchet.py --out mutants.out --write", file=sys.stderr)
        return 1
    print("mutants-ratchet: OK (no regression vs baseline)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
