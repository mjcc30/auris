#!/usr/bin/env python3
"""UX/UI/DX front score (0-100) with ratchet (#479, fiabilisé #501). Stdlib only.

Reads JSON artifacts (each optional — a missing input is EXCLUDED from the
category mean and listed as "non mesuré", never counted as 0), plus inputs
computed from the checkout (bundle size from ui/dist, e2e coverage per view
from ui/src/views + ui/e2e), and produces:

    global = (0.4*UX + 0.3*UI + 0.3*DX) renormalized over measured categories

  UX (0.4): axe (impact-weighted violations), console errors, duplicated
            visible labels per view, Web Vitals (LCP/INP/CLS), horizontal
            overflow per view (412px + 1600px)
  UI (0.3): first-screen bundle (gzip bytes, budget #177)
  DX (0.3): vitest coverage (statements/branches/functions/lines), % of views
            with a dedicated e2e spec, i18n audit OK, comments-EN ratchet OK
  REVIEW (hors score, hors ratchet — #501): visual diff vs main (% pixels
            changed per view, #478). A pixel volume is not a quality: the
            real visual gate is the human before/after screenshot review.

Every category is reported as an auditable "vector": each input names its
concrete issues (axe id/impact@view, duplicated label@view, overflow views,
console errors per view, perf numbers, bundle bytes) in the report.

Artifacts (dir given by --artifacts, default ui/uxdx-artifacts):
  axe.json          {"screens":[{"name":str,"violations":[{"id":str,"impact":str}]}]}
  console.json      {"views":[{"view":str,"errors":[str]}]}
  labels.json       {"views":[{"view":str,"duplicates":[{"text":str,"count":int}]}]}
  perf.json         {"lcp_ms":float,"inp_ms":float,"cls":float}
  overflow.json     {"views":[{"view":str,"overflow":bool}]}
  visual-diff.json  {"threshold_pct":float,"views":[{"view":str,"pct":float}]}
  bundle.json       {"first_screen_gzip_bytes":int}
  coverage.json     {"statements":pct,"branches":pct,"functions":pct,"lines":pct}
                    (vitest coverage-summary.json "total" shape also accepted)
  storybook-coverage.json  optional nyc json-summary of the storybook
                    test-runner coverage (--coverage); blended with coverage.json
  i18n.json         {"ok":bool}
  comments-en.json  {"ok":bool}

Ratchet: fails (exit 1) when any measured input drops below
tools/uxdx-baseline.json minus a per-input noise margin (NOISE: axe 10,
console 30, perf 10 points — those vary with the CI runner; deterministic
inputs keep tolerance 0, plus --tolerance). Missing inputs and the "review"
category are ignored by the ratchet. --ratchet-history adds a sliding ratchet:
a deterministic input (noise 0, not review) dropping below the last entry of
the history file (different ref) also fails. --write refreshes the baseline
(pattern of mutants-ratchet.py). --marker writes a file on regression so CI
can fail in a later step. Binary gates (i18n, comments-en, bundle budget,
ratchet) stay hard-failing jobs; the 0-100 score itself is directional only.

CI usage:
    python3 tools/uxdx_score.py --artifacts ui/uxdx-artifacts \
        --dist ui/dist --views-dir ui/src/views --specs-dir ui/e2e \
        --baseline tools/uxdx-baseline.json --history tools/uxdx-history.jsonl \
        --report uxdx-report.md

Local usage (refresh baseline):
    python3 tools/uxdx_score.py --write
"""

import argparse
import datetime
import json
import os
import re
import sys
import gzip
from pathlib import Path

WEIGHTS = {"ux": 0.4, "ui": 0.3, "dx": 0.3}

IMPACT_PENALTY = {"critical": 10.0, "serious": 5.0, "moderate": 2.0, "minor": 1.0}
CONSOLE_ERROR_PENALTY = 10.0
DUP_LABEL_PENALTY = 5.0
OVERFLOW_PENALTY = 20.0

BUNDLE_GOOD = 250_000   # gzip bytes, first screen (#177 budget)
BUNDLE_BAD = 400_000
LCP_GOOD_MS, LCP_BAD_MS = 2500.0, 4000.0
INP_GOOD_MS, INP_BAD_MS = 200.0, 500.0
CLS_GOOD, CLS_BAD = 0.1, 0.25


def clamp100(x: float) -> float:
    return max(0.0, min(100.0, float(x)))


def _linear(value: float, good: float, bad: float) -> float:
    """100 at <=good, 0 at >=bad, linear between."""
    if value <= good:
        return 100.0
    if value >= bad:
        return 0.0
    return 100.0 * (1.0 - (value - good) / (bad - good))


def load_json(artifacts: Path, name: str):
    p = artifacts / name
    if not p.is_file():
        return None
    return json.loads(p.read_text(encoding="utf-8"))


# ---- per-input scorers: each returns (score, missing, detail) ----

def score_axe(data):
    if data is None:
        return 0.0, True, "no axe.json"
    penalty = 0.0
    seen = []
    for screen in data.get("screens", []):
        for v in screen.get("violations", []):
            penalty += IMPACT_PENALTY.get(v.get("impact"), IMPACT_PENALTY["minor"])
            seen.append(f"{v.get('id')}/{v.get('impact')}@{screen.get('name')}")
    # #501 : le détail nomme chaque violation (id/impact/vue) -> auditable
    detail = f"{len(seen)} violations: " + "; ".join(seen) if seen else "0 violations"
    return clamp100(100.0 - penalty), False, detail


def score_console(data):
    if data is None:
        return 0.0, True, "no console.json"
    total = 0
    parts = []
    for v in data.get("views", []):
        errs = v.get("errors", [])
        total += len(errs)
        if errs:
            parts.append(f"{v.get('view')}: " + ", ".join(errs))
    # #501 : détail = vue + message de chaque erreur
    detail = f"{total} console errors" + (": " + "; ".join(parts) if parts else "")
    return clamp100(100.0 - CONSOLE_ERROR_PENALTY * total), False, detail


def score_labels(data):
    if data is None:
        return 0.0, True, "no labels.json"
    dups = 0
    parts = []
    for v in data.get("views", []):
        for d in v.get("duplicates", []):
            dups += 1
            parts.append(f"'{d.get('text')}' x{d.get('count')} @{v.get('view')}")
    # #501 : détail = label dupliqué nommé + sa vue
    detail = f"{dups} duplicated labels" + (": " + "; ".join(parts) if parts else "")
    return clamp100(100.0 - DUP_LABEL_PENALTY * dups), False, detail


def lcp_score(ms: float) -> float:
    return _linear(ms, LCP_GOOD_MS, LCP_BAD_MS)


def inp_score(ms: float) -> float:
    return _linear(ms, INP_GOOD_MS, INP_BAD_MS)


def cls_score(cls: float) -> float:
    return _linear(cls, CLS_GOOD, CLS_BAD)


def score_perf(data):
    if data is None:
        return 0.0, True, "no perf.json"
    s = (lcp_score(data.get("lcp_ms", LCP_BAD_MS))
         + inp_score(data.get("inp_ms", INP_BAD_MS))
         + cls_score(data.get("cls", CLS_BAD))) / 3.0
    return clamp100(s), False, f"lcp={data.get('lcp_ms')}ms inp={data.get('inp_ms')}ms cls={data.get('cls')}"


def score_overflow(data):
    if data is None:
        return 0.0, True, "no overflow.json"
    over = [v.get("view") for v in data.get("views", []) if v.get("overflow")]
    # #501 : détail = vues en overflow nommées
    detail = f"{len(over)} views with horizontal overflow" + (": " + ", ".join(map(str, over)) if over else "")
    return clamp100(100.0 - OVERFLOW_PENALTY * len(over)), False, detail


def score_visual_diff(data):
    if data is None:
        return 0.0, True, "no visual-diff.json (#478 not landed yet)"
    views = data.get("views", [])
    threshold = float(data.get("threshold_pct", 0.5))
    if not views:
        return 0.0, True, "visual-diff.json empty"
    ok = sum(1 for v in views if float(v.get("pct", 100.0)) <= threshold)
    return clamp100(100.0 * ok / len(views)), False, f"{ok}/{len(views)} views under {threshold}% changed"


def bundle_score(nbytes: int) -> float:
    return _linear(nbytes, BUNDLE_GOOD, BUNDLE_BAD)


def score_bundle(data):
    if data is None:
        return 0.0, True, "no bundle.json"
    return clamp100(bundle_score(int(data.get("first_screen_gzip_bytes", BUNDLE_BAD)))), False, \
        f"{data.get('first_screen_gzip_bytes')} gzip bytes"


def _pct(x) -> float:
    # vitest json-summary gives {"pct": 10.27} or a bare number
    if isinstance(x, dict):
        return float(x.get("pct", 0.0))
    return float(x)


def _coverage_mean(src) -> float:
    # accept flat {"statements": pct, ...} and {"total": {...}} shapes
    # (vitest coverage-summary.json and nyc json-summary both work)
    total = src.get("total", src)
    return (_pct(total["statements"]) + _pct(total["branches"])
            + _pct(total["functions"]) + _pct(total["lines"])) / 4.0


def score_coverage(data, storybook=None):
    """Mean of statements/branches/functions/lines pct. `data` is the vitest
    coverage; `storybook` is the optional nyc json-summary produced by the
    storybook test-runner (--coverage). When both are present the entry score
    is the mean of the two sources (unit tests + interaction tests); a missing
    or malformed source is skipped, and the entry is "missing" only when no
    source is usable."""
    parts = []
    for label, src in (("vitest", data), ("storybook", storybook)):
        if src is None:
            continue
        try:
            parts.append((label, _coverage_mean(src)))
        except (KeyError, TypeError, ValueError):
            continue
    if not parts:
        return 0.0, True, "no coverage.json"
    score = sum(s for _, s in parts) / len(parts)
    detail = " + ".join(f"{label} {s:.1f}%" for label, s in parts)
    return clamp100(score), False, f"{detail} -> mean {score:.1f}%"


def views_coverage(views_dir: Path, specs_dir: Path):
    """% of views (ui/src/views/*.tsx, excluding *.test.tsx and types.ts) that
    have at least one dedicated e2e spec (spec filename contains the view id)."""
    if views_dir is None or specs_dir is None or not views_dir.is_dir() or not specs_dir.is_dir():
        return 0.0, {"total": 0, "covered": [], "missing": True}
    view_ids = sorted(
        p.stem.lower() for p in views_dir.glob("*.tsx")
        if not p.stem.endswith(".test")
    )
    view_ids = [v for v in view_ids if v != "types"]
    spec_names = [p.name.lower() for p in specs_dir.glob("*.spec.ts")]
    covered = [v for v in view_ids if any(v in s for s in spec_names)]
    total = len(view_ids)
    if total == 0:
        return 0.0, {"total": 0, "covered": [], "missing": True}
    return 100.0 * len(covered) / total, {"total": total, "covered": covered}


def score_bool(data, name):
    if data is None:
        return 0.0, True, f"no {name}.json"
    return (100.0 if data.get("ok") else 0.0), False, "ok" if data.get("ok") else "FAIL"


def first_screen_gzip(dist_dir: Path):
    """First-screen gzip bytes (JS+CSS referenced by dist/index.html) — same
    measurement as tools/bundle-budget.py (#177)."""
    if dist_dir is None:
        return None
    index = dist_dir / "index.html"
    if not index.is_file():
        return None
    html = index.read_text(encoding="utf-8")
    assets = set(re.findall(r'(?:src|href)="(/assets/[^"]+)"', html))
    total = 0
    for a in assets:
        f = dist_dir / a.lstrip("/")
        if f.is_file():
            total += len(gzip.compress(f.read_bytes(), 6))
    return total


def compute_inputs(artifacts: Path, dist_dir, views_dir, specs_dir) -> dict:
    """Returns {input_name: {"score": float, "missing": bool, "detail": str, "category": str}}."""
    inputs = {}
    for name, fn in [
        ("axe", lambda: score_axe(load_json(artifacts, "axe.json"))),
        ("console", lambda: score_console(load_json(artifacts, "console.json"))),
        ("labels", lambda: score_labels(load_json(artifacts, "labels.json"))),
        ("perf", lambda: score_perf(load_json(artifacts, "perf.json"))),
        ("overflow", lambda: score_overflow(load_json(artifacts, "overflow.json"))),
    ]:
        s, missing, detail = fn()
        inputs[name] = {"score": s, "missing": missing, "detail": detail, "category": "ux"}

    s, missing, detail = score_visual_diff(load_json(artifacts, "visual-diff.json"))
    # #501 : visual-diff mesure un volume de pixels changés, pas une qualité.
    # Catégorie "review" : hors score pondéré et hors ratchet — la revue humaine
    # des captures before/after (pr-screenshots + merge) est le vrai gate visuel.
    inputs["visual-diff"] = {"score": s, "missing": missing, "detail": detail, "category": "review"}
    bundle = load_json(artifacts, "bundle.json")
    if bundle is None:
        nbytes = first_screen_gzip(dist_dir)
        bundle = {"first_screen_gzip_bytes": nbytes} if nbytes is not None else None
    s, missing, detail = score_bundle(bundle)
    inputs["bundle"] = {"score": s, "missing": missing, "detail": detail, "category": "ui"}

    s, missing, detail = score_coverage(load_json(artifacts, "coverage.json"),
                                        load_json(artifacts, "storybook-coverage.json"))
    inputs["coverage"] = {"score": s, "missing": missing, "detail": detail, "category": "dx"}
    vc, vdetail = views_coverage(views_dir, specs_dir)
    inputs["views-e2e"] = {"score": vc, "missing": vdetail.get("missing", False),
                          "detail": f"{len(vdetail.get('covered', []))}/{vdetail.get('total', 0)} views with e2e spec",
                          "category": "dx"}
    for name, fname in [("i18n", "i18n.json"), ("comments-en", "comments-en.json")]:
        s, missing, detail = score_bool(load_json(artifacts, fname), fname)
        inputs[name] = {"score": s, "missing": missing, "detail": detail, "category": "dx"}
    return inputs


def compute_scores(inputs: dict) -> dict:
    # #501 : une entrée manquante n'est PAS un 0 — elle est exclue de la
    # moyenne de sa catégorie et listée dans "missing". Une catégorie sans
    # aucune entrée mesurée vaut None ; le global est renormalisé sur les poids
    # des seules catégories mesurées (None si aucune ne l'est).
    def cat(c):
        vals = [e["score"] for e in inputs.values()
                if e["category"] == c and not e["missing"]]
        return round(sum(vals) / len(vals), 2) if vals else None
    ux, ui, dx = cat("ux"), cat("ui"), cat("dx")
    measured = {c: v for c, v in (("ux", ux), ("ui", ui), ("dx", dx)) if v is not None}
    if measured:
        glob = round(sum(WEIGHTS[c] * measured[c] for c in measured)
                     / sum(WEIGHTS[c] for c in measured), 2)
    else:
        glob = None
    return {"ux": ux, "ui": ui, "dx": dx, "global": glob,
            "missing": sorted(n for n, e in inputs.items() if e["missing"])}


def render_report(scores: dict, inputs: dict, regressions: list) -> str:
    def fmt(v):
        return f"{v:.2f}" if v is not None else "non mesuré"
    lines = ["## UX/UI/DX score (#479)", ""]
    lines.append("| catégorie | score | poids |")
    lines.append("| --- | --- | --- |")
    for c in ("ux", "ui", "dx"):
        lines.append(f"| {c.upper()} | {fmt(scores[c])} | {WEIGHTS[c]} |")
    lines.append(f"| **Global** | **{fmt(scores['global'])}** | 1.0 |")
    lines.append("")
    lines.append("| entrée | catégorie | score | statut |")
    lines.append("| --- | --- | --- | --- |")
    for name, e in inputs.items():
        status = "**missing**" if e["missing"] else e["detail"]
        lines.append(f"| {name} | {e['category'].upper()} | {e['score']:.1f} | {status} |")
    lines.append("")
    # #501 : vecteur auditable — chaque catégorie se décompose en entrées
    # nommées avec leur détail, comme le vecteur d'un CVSS.
    lines.append("### Vecteur (chaque point est traçable)")
    for c in ("ux", "ui", "dx"):
        entries = [(n, e) for n, e in inputs.items()
                   if e["category"] == c and not e["missing"]]
        if not entries:
            continue
        vec = ", ".join(f"{n} {e['score']:.1f} ({e['detail']})" for n, e in sorted(entries))
        s = scores[c]
        head = f"{s:.2f}" if s is not None else "non mesuré"
        lines.append(f"- **{c.upper()}** {head} = {vec}")
    review = [(n, e) for n, e in inputs.items() if e["category"] == "review"]
    if review:
        lines.append("")
        lines.append("### Revue (hors score, hors ratchet — gate humain)")
        for n, e in sorted(review):
            status = "non mesuré" if e["missing"] else e["detail"]
            lines.append(f"- {n}: {e['score']:.1f} — {status}")
    if scores.get("missing"):
        lines.append("")
        lines.append("### Non mesuré (exclu du score, ignoré par le ratchet)")
        lines.append("- " + ", ".join(scores["missing"]))
    lines.append("")
    if regressions:
        lines.append("### Ratchet: **FAIL** (entrée < baseline - bruit)")
        for r in regressions:
            lines.append(f"- {r}")
    else:
        lines.append("### Ratchet: PASS (chaque entrée >= baseline - marge de bruit)")
    return "\n".join(lines) + "\n"


# Marge de bruit (points de score) par entrée bruyante : axe, console et perf
# varient selon le runner CI (thème actif, charge, réseau mock). visual-diff
# est en catégorie "review" (#501) : hors score et hors ratchet, donc hors
# NOISE. Les entrées déterministes (coverage, bundle, labels, overflow, i18n,
# comments-en, views-e2e) gardent une tolérance 0.
NOISE = {"axe": 10.0, "console": 30.0, "perf": 10.0}


def check_ratchet(scores: dict, inputs: dict, baseline: dict, tolerance: float) -> list:
    """Ratchet bloquant par entrée : fail si une entrée passe sous
    baseline - NOISE - tolerance. Global/catégories restent informatifs."""
    regressions = []
    base_inputs = baseline.get("inputs", {})
    for name, base_score in base_inputs.items():
        entry = inputs.get(name)
        # Une entrée absente (ex: visual-diff.json non généré pour cette PR,
        # #478) est ignorée par le ratchet : on ne peut pas régresser sur ce
        # qu'on ne mesure pas — elle reste signalée "missing" dans le rapport.
        if entry is None or entry.get("missing"):
            continue
        # #501 : catégorie "review" (visual-diff) — jamais de gate automatique,
        # la revue humaine des captures before/after est le vrai gate visuel.
        if entry.get("category") == "review":
            continue
        limit = base_score - NOISE.get(name, 0.0) - tolerance
        # #501 (fiabilité) : comparaison à la précision affichée du rapport
        # (0,1 pt) — le bruit flottant inter-runner (storybook/vitest ~0,01 pt,
        # ex. baseline 28.90625 vs mesuré 28.9) ne doit pas déclencher le
        # ratchet ; une baisse visible au dixième bloque toujours.
        if round(entry["score"], 1) < round(limit, 1):
            regressions.append(
                f"entrée {name}: {entry['score']:.1f} < baseline {base_score:.1f} - bruit {NOISE.get(name, 0.0):.0f}"
            )
    return regressions


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--artifacts", default="ui/uxdx-artifacts")
    ap.add_argument("--dist", default="ui/dist")
    ap.add_argument("--views-dir", default="ui/src/views")
    ap.add_argument("--specs-dir", default="ui/e2e")
    ap.add_argument("--baseline", default="tools/uxdx-baseline.json")
    ap.add_argument("--history", default=None)
    ap.add_argument("--tolerance", type=float, default=0.0)
    ap.add_argument("--ratchet-history", action="store_true",
                    help="#501: sliding ratchet — fail if a deterministic input drops "
                         "below the last recorded history entry")
    ap.add_argument("--write", action="store_true", help="refresh the baseline (accepted change)")
    ap.add_argument("--report", default=None, help="write the markdown report to this path")
    ap.add_argument("--marker", default=None, help="write this file when the ratchet regresses (CI gate)")
    ap.add_argument("--ref", default=os.environ.get("GITHUB_SHA", "local"))
    args = ap.parse_args(argv)

    artifacts = Path(args.artifacts)
    inputs = compute_inputs(artifacts, Path(args.dist) if args.dist else None,
                            Path(args.views_dir) if args.views_dir else None,
                            Path(args.specs_dir) if args.specs_dir else None)
    scores = compute_scores(inputs)

    baseline_path = Path(args.baseline)
    regressions: list = []
    if args.write:
        baseline = {"global": scores["global"],
                    "categories": {"ux": scores["ux"], "ui": scores["ui"], "dx": scores["dx"]},
                    "inputs": {k: v["score"] for k, v in inputs.items() if not v["missing"]}}
        baseline_path.write_text(json.dumps(baseline, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        print(f"uxdx-score: baseline written to {baseline_path} (global={scores['global']})")
    elif baseline_path.is_file():
        baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
        regressions = check_ratchet(scores, inputs, baseline, args.tolerance)

    # #501 : ratchet glissant — sur les entrées déterministes uniquement
    # (bruit 0, hors catégorie "review"), toute baisse par rapport au dernier
    # entry de l'historique (ref différent) est une régression.
    if args.ratchet_history and args.history:
        hp = Path(args.history)
        if hp.is_file():
            rows = [l for l in hp.read_text(encoding="utf-8").strip().splitlines() if l.strip()]
            if rows:
                prev = json.loads(rows[-1])
                prev_inputs = prev.get("inputs") or {}
                if prev.get("ref") and prev["ref"] != args.ref and prev_inputs:
                    for name, entry in inputs.items():
                        if entry["missing"] or entry.get("category") == "review":
                            continue
                        if NOISE.get(name, 0.0) != 0.0:
                            continue
                        if name in prev_inputs and round(entry["score"], 1) < round(prev_inputs[name] - args.tolerance, 1):
                            regressions.append(
                                f"entrée {name}: {entry['score']:.1f} < historique "
                                f"{str(prev['ref'])[:7]} {prev_inputs[name]:.1f}")

    if regressions and args.marker:
        Path(args.marker).write_text("\n".join(regressions) + "\n", encoding="utf-8")

    if args.history:
        rec = {"ts": datetime.datetime.now(datetime.timezone.utc).isoformat(), "ref": args.ref,
               "global": scores["global"], "ux": scores["ux"], "ui": scores["ui"], "dx": scores["dx"],
               # #501 : les entrées mesurées sont historisées pour le ratchet
               # glissant (--ratchet-history) ; les manquantes sont exclues.
               "inputs": {k: v["score"] for k, v in inputs.items() if not v["missing"]}}
        with open(args.history, "a", encoding="utf-8") as f:
            f.write(json.dumps(rec, sort_keys=True) + "\n")

    report = render_report(scores, inputs, regressions)
    print(report)
    if args.report:
        Path(args.report).write_text(report, encoding="utf-8")

    if regressions:
        print("uxdx-score: REGRESSION vs baseline:", file=sys.stderr)
        for r in regressions:
            print(f"  - {r}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
