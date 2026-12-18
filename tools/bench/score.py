#!/usr/bin/env python
"""Aggregate a results.jsonl into a per-role, per-model report (Markdown + JSON).

Quality of one trial, 0-100 (also documented in README.md):

  code    60 hidden tests pass + 10 it builds (free when the hidden tests pass)
          + 20 clippy clean (-D warnings) + 10 autonomy
          (10 with no retry or block, 5 with one, 0 with two or more).
          An agent error scores 0.
  review  70 * recall of the expected issues + 30 * (1 - min(1, false_positives / 3)).
          A clean diff has no recall: 100 * (1 - min(1, false_positives / 3)).

Cost of a model = mean cost per trial; quality/$ = mean quality / mean cost.
Both are null when a price or a token count is unknown: nothing is invented.
"""

import argparse
import json
import sys
from collections import defaultdict
from pathlib import Path


def _autonomy(row):
    n = (row.get("retries") or 0) + (row.get("blocks") or 0)
    return 10 if n == 0 else 5 if n == 1 else 0


def trial_quality(row):
    if row.get("error"):
        return 0
    if row["role"] == "code":
        hidden = bool(row.get("hidden_ok"))
        builds = hidden or bool(row.get("build_ok"))
        return 60 * hidden + 10 * builds + 20 * bool(row.get("clippy_ok")) + _autonomy(row)
    fp = row.get("false_positives") or 0
    precision = 1 - min(1, fp / 3)
    expected = row.get("expected") or []
    if not expected:
        return 100 * precision
    recall = len(row.get("matched") or []) / len(expected)
    return 70 * recall + 30 * precision


def _mean(values):
    values = [v for v in values if v is not None]
    return sum(values) / len(values) if values else None


def aggregate(rows):
    groups = defaultdict(list)
    for r in rows:
        groups[(r["role"], r["backend"], r["model"])].append(r)
    out = []
    for (role, backend, model), rs in sorted(groups.items()):
        # a model is only as cheap as its worst-known trial: any unknown cost makes the mean unknown
        costs = [r.get("cost_usd") for r in rs]
        cost = None if any(c is None for c in costs) else _mean(costs)
        q = _mean([trial_quality(r) for r in rs])
        out.append({
            "role": role, "backend": backend, "model": model, "trials": len(rs),
            "success_rate": sum(1 for r in rs if r.get("success")) / len(rs),
            "mean_quality": q,
            "mean_cost_usd": cost,
            "quality_per_usd": q / cost if cost else None,
            "mean_duration_s": _mean([r.get("duration_s") for r in rs]),
            "mean_input_tokens": _mean([r.get("input_tokens") for r in rs]),
            "mean_output_tokens": _mean([r.get("output_tokens") for r in rs]),
        })
    return out


def _fmt(v, spec):
    return "n/a" if v is None else format(v, spec)


def to_markdown(agg):
    lines = [
        "| role | backend | model | trials | success | quality | cost/trial ($) | quality/$ | duration (s) |",
        "|---|---|---|---|---|---|---|---|---|",
    ]
    for a in sorted(agg, key=lambda a: (a["role"], -(a["mean_quality"] or 0))):
        lines.append(
            f"| {a['role']} | {a['backend']} | {a['model']} | {a['trials']} | {a['success_rate']:.0%} "
            f"| {_fmt(a['mean_quality'], '.1f')} | {_fmt(a['mean_cost_usd'], '.4f')} "
            f"| {_fmt(a['quality_per_usd'], '.0f')} | {_fmt(a['mean_duration_s'], '.0f')} |"
        )
    return "\n".join(lines) + "\n"


def read_rows(path):
    return [json.loads(line) for line in Path(path).read_text(encoding="utf-8").splitlines() if line.strip()]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("results", help="results.jsonl written by run.py")
    ap.add_argument("--out-dir", help="where to write score.md and score.json (default: next to results)")
    args = ap.parse_args(argv)
    agg = aggregate(read_rows(args.results))
    out = Path(args.out_dir) if args.out_dir else Path(args.results).parent
    (out / "score.md").write_text(to_markdown(agg), encoding="utf-8")
    (out / "score.json").write_text(json.dumps(agg, indent=2), encoding="utf-8")
    print(to_markdown(agg))
    return 0


if __name__ == "__main__":
    sys.exit(main())
