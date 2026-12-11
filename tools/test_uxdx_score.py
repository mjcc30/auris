#!/usr/bin/env python3
"""Tests for tools/uxdx_score.py (#479 — UX/UI/DX score + ratchet).

Run: python3 -m unittest discover -s tools -p 'test_*.py' -v
"""

import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def load(name: str, rel: str):
    spec = importlib.util.spec_from_file_location(name, ROOT / rel)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


uxdx = load("uxdx_score", "tools/uxdx_score.py")


def perfect_artifacts(d: Path) -> None:
    d.mkdir(parents=True, exist_ok=True)
    (d / "axe.json").write_text(json.dumps({"screens": [{"name": "Accueil", "violations": []}]}), encoding="utf-8")
    (d / "console.json").write_text(json.dumps({"views": [{"view": "home", "errors": []}]}), encoding="utf-8")
    (d / "labels.json").write_text(json.dumps({"views": [{"view": "home", "duplicates": []}]}), encoding="utf-8")
    (d / "perf.json").write_text(json.dumps({"lcp_ms": 1200.0, "inp_ms": 80.0, "cls": 0.0}), encoding="utf-8")
    (d / "overflow.json").write_text(json.dumps({"views": [{"view": "home", "overflow": False}]}), encoding="utf-8")
    (d / "visual-diff.json").write_text(json.dumps({"threshold_pct": 0.5, "views": [{"view": "home", "pct": 0.0}]}), encoding="utf-8")
    (d / "bundle.json").write_text(json.dumps({"first_screen_gzip_bytes": 200_000}), encoding="utf-8")
    (d / "coverage.json").write_text(json.dumps({"statements": 100.0, "branches": 100.0, "functions": 100.0, "lines": 100.0}), encoding="utf-8")
    (d / "i18n.json").write_text(json.dumps({"ok": True}), encoding="utf-8")
    (d / "comments-en.json").write_text(json.dumps({"ok": True}), encoding="utf-8")


def perfect_env(td: str):
    """Artifacts + views + specs all perfect -> global 100. Idempotent: existing
    artifact files are kept (so a test can degrade one after the first run)."""
    art = Path(td) / "art"
    if not (art / "console.json").is_file():
        perfect_artifacts(art)
    views = Path(td) / "views"; specs = Path(td) / "specs"
    views.mkdir(exist_ok=True); specs.mkdir(exist_ok=True)
    if not (views / "Home.tsx").is_file():
        (views / "Home.tsx").write_text("", encoding="utf-8")
    if not (specs / "home.spec.ts").is_file():
        (specs / "home.spec.ts").write_text("", encoding="utf-8")
    return art, views, specs
    (d / "axe.json").write_text(json.dumps({"screens": [{"name": "Accueil", "violations": []}]}), encoding="utf-8")
    (d / "console.json").write_text(json.dumps({"views": [{"view": "home", "errors": []}]}), encoding="utf-8")
    (d / "labels.json").write_text(json.dumps({"views": [{"view": "home", "duplicates": []}]}), encoding="utf-8")
    (d / "perf.json").write_text(json.dumps({"lcp_ms": 1200.0, "inp_ms": 80.0, "cls": 0.0}), encoding="utf-8")
    (d / "overflow.json").write_text(json.dumps({"views": [{"view": "home", "overflow": False}]}), encoding="utf-8")
    (d / "visual-diff.json").write_text(json.dumps({"threshold_pct": 0.5, "views": [{"view": "home", "pct": 0.0}]}), encoding="utf-8")
    (d / "bundle.json").write_text(json.dumps({"first_screen_gzip_bytes": 200_000}), encoding="utf-8")
    (d / "coverage.json").write_text(json.dumps({"statements": 80.0, "branches": 70.0, "functions": 60.0, "lines": 75.0}), encoding="utf-8")



class TestScoringMath(unittest.TestCase):
    def test_weights_sum_to_one(self):
        self.assertAlmostEqual(sum(uxdx.WEIGHTS.values()), 1.0)

    def test_perfect_inputs_score_100(self):
        with tempfile.TemporaryDirectory() as td:
            art, views, specs = perfect_env(td)
            inputs = uxdx.compute_inputs(art, dist_dir=None, views_dir=views, specs_dir=specs)
            scores = uxdx.compute_scores(inputs)
            self.assertEqual(scores["global"], 100.0)
            self.assertEqual(scores["ux"], 100.0)
            self.assertEqual(scores["ui"], 100.0)
            self.assertEqual(scores["dx"], 100.0)

    def test_missing_artifacts_flagged_zero_no_crash(self):
        with tempfile.TemporaryDirectory() as td:
            art = Path(td) / "art"
            art.mkdir()
            inputs = uxdx.compute_inputs(art, dist_dir=None, views_dir=None, specs_dir=None)
            for name, entry in inputs.items():
                self.assertTrue(entry["missing"], name)
                self.assertEqual(entry["score"], 0.0, name)
            scores = uxdx.compute_scores(inputs)
            self.assertEqual(scores["global"], 0.0)

    def test_axe_impact_penalties(self):
        data = {"screens": [{"name": "A", "violations": [
            {"id": "x", "impact": "critical"}, {"id": "y", "impact": "serious"},
            {"id": "z", "impact": "moderate"}, {"id": "w", "impact": "minor"},
        ]}]}
        score, missing, _ = uxdx.score_axe(data)
        self.assertFalse(missing)
        self.assertAlmostEqual(score, 100.0 - (10 + 5 + 2 + 1))

    def test_axe_unknown_impact_counts_minor(self):
        score, _, _ = uxdx.score_axe({"screens": [{"name": "A", "violations": [{"id": "x", "impact": "weird"}]}]})
        self.assertAlmostEqual(score, 99.0)

    def test_console_penalty(self):
        score, _, _ = uxdx.score_console({"views": [{"view": "a", "errors": ["e1", "e2"]}, {"view": "b", "errors": ["e3"]}]})
        self.assertAlmostEqual(score, 100.0 - 3 * uxdx.CONSOLE_ERROR_PENALTY)

    def test_labels_penalty(self):
        score, _, _ = uxdx.score_labels({"views": [{"view": "a", "duplicates": [{"text": "Recherche", "count": 3}]}]})
        self.assertAlmostEqual(score, 100.0 - uxdx.DUP_LABEL_PENALTY)

    def test_perf_thresholds(self):
        self.assertEqual(uxdx.lcp_score(2500.0), 100.0)
        self.assertEqual(uxdx.lcp_score(4000.0), 0.0)
        self.assertEqual(uxdx.inp_score(200.0), 100.0)
        self.assertEqual(uxdx.inp_score(500.0), 0.0)
        self.assertEqual(uxdx.cls_score(0.1), 100.0)
        self.assertEqual(uxdx.cls_score(0.25), 0.0)
        s, _, _ = uxdx.score_perf({"lcp_ms": 1000.0, "inp_ms": 100.0, "cls": 0.0})
        self.assertEqual(s, 100.0)

    def test_overflow_penalty(self):
        score, _, _ = uxdx.score_overflow({"views": [{"view": "a", "overflow": True}, {"view": "b", "overflow": False}]})
        self.assertAlmostEqual(score, 100.0 - uxdx.OVERFLOW_PENALTY)

    def test_visual_diff_threshold(self):
        data = {"threshold_pct": 0.5, "views": [{"view": "a", "pct": 0.2}, {"view": "b", "pct": 2.0}]}
        score, _, _ = uxdx.score_visual_diff(data)
        self.assertAlmostEqual(score, 50.0)

    def test_bundle_score(self):
        self.assertEqual(uxdx.bundle_score(200_000), 100.0)
        self.assertAlmostEqual(uxdx.bundle_score(325_000), 50.0)
        self.assertEqual(uxdx.bundle_score(500_000), 0.0)

    def test_coverage_accepts_vitest_summary_shape(self):
        vitest = {"total": {"statements": {"pct": 80.0}, "branches": {"pct": 70.0}, "functions": {"pct": 60.0}, "lines": {"pct": 75.0}}}
        score, _, _ = uxdx.score_coverage(vitest)
        self.assertAlmostEqual(score, 71.25)

    def test_coverage_blends_storybook_nyc_summary(self):
        # nyc json-summary shape: {"total": {"lines": {"pct": 90.0}, ...}}
        vitest = {"statements": 80.0, "branches": 70.0, "functions": 60.0, "lines": 75.0}
        nyc = {"total": {"statements": {"pct": 100.0}, "branches": {"pct": 90.0}, "functions": {"pct": 80.0}, "lines": {"pct": 85.0}}}
        score, missing, detail = uxdx.score_coverage(vitest, nyc)
        self.assertFalse(missing)
        self.assertAlmostEqual(score, (71.25 + 88.75) / 2.0)
        self.assertIn("storybook", detail)

    def test_coverage_storybook_only_and_none(self):
        nyc = {"total": {"statements": {"pct": 100.0}, "branches": {"pct": 100.0}, "functions": {"pct": 100.0}, "lines": {"pct": 100.0}}}
        score, missing, _ = uxdx.score_coverage(None, nyc)
        self.assertFalse(missing)
        self.assertAlmostEqual(score, 100.0)
        score, missing, _ = uxdx.score_coverage(None, None)
        self.assertTrue(missing)
        self.assertEqual(score, 0.0)

    def test_coverage_skips_malformed_storybook(self):
        vitest = {"statements": 80.0, "branches": 70.0, "functions": 60.0, "lines": 75.0}
        score, missing, detail = uxdx.score_coverage(vitest, {"total": {"lines": {"pct": 1.0}}})
        self.assertFalse(missing)
        self.assertAlmostEqual(score, 71.25)
        self.assertNotIn("storybook", detail)

    def test_views_coverage_scan(self):
        with tempfile.TemporaryDirectory() as td:
            views = Path(td) / "views"; specs = Path(td) / "specs"
            views.mkdir(); specs.mkdir()
            (views / "Home.tsx").write_text("", encoding="utf-8")
            (views / "Search.tsx").write_text("", encoding="utf-8")
            (views / "types.ts").write_text("", encoding="utf-8")
            (views / "Queue.test.tsx").write_text("", encoding="utf-8")
            (specs / "home.spec.ts").write_text("", encoding="utf-8")
            (specs / "a11y.spec.ts").write_text("", encoding="utf-8")
            score, detail = uxdx.views_coverage(views, specs)
            # 2 real views (Home, Search), 1 covered by home.spec.ts
            self.assertAlmostEqual(score, 50.0)
            self.assertIn("home", detail["covered"])
            self.assertEqual(detail["total"], 2)


class TestRatchet(unittest.TestCase):
    def _run(self, td: str, baseline: Path, extra=()):
        art, views, specs = perfect_env(td)
        argv = ["--artifacts", str(art), "--baseline", str(baseline),
                "--views-dir", str(views), "--specs-dir", str(specs), "--dist", "",
                *extra]
        return uxdx.main(argv), art

    def test_write_then_check_passes(self):
        with tempfile.TemporaryDirectory() as td:
            baseline = Path(td) / "baseline.json"
            rc, _ = self._run(td, baseline, ["--write"])
            self.assertEqual(rc, 0)
            data = json.loads(baseline.read_text(encoding="utf-8"))
            self.assertEqual(data["global"], 100.0)
            rc, _ = self._run(td, baseline)
            self.assertEqual(rc, 0)

    def test_regression_on_stable_input_fails_and_writes_marker(self):
        with tempfile.TemporaryDirectory() as td:
            baseline = Path(td) / "baseline.json"
            marker = Path(td) / "regression"
            self._run(td, baseline, ["--write"])
            _, art = self._run(td, baseline)
            # i18n casse : entrée déterministe, bruit 0 -> régression bloquante
            (art / "i18n.json").write_text(json.dumps({"ok": False}), encoding="utf-8")
            rc, _ = self._run(td, baseline, ["--marker", str(marker)])
            self.assertEqual(rc, 1)
            self.assertTrue(marker.is_file())
            self.assertIn("i18n", marker.read_text(encoding="utf-8"))

    def test_noise_absorbs_e2e_flakiness(self):
        with tempfile.TemporaryDirectory() as td:
            baseline = Path(td) / "baseline.json"
            self._run(td, baseline, ["--write"])
            _, art = self._run(td, baseline)
            # 1 erreur console = -10 < marge de bruit console (30) -> pas de fail
            (art / "console.json").write_text(json.dumps({"views": [{"view": "home", "errors": ["boom"]}]}), encoding="utf-8")
            rc, _ = self._run(td, baseline)
            self.assertEqual(rc, 0)

    def test_missing_input_skipped_by_ratchet(self):
        # #478 : visual-diff.json n'existe que si le workflow pr-screenshots a
        # tourné pour la PR. Une entrée absente ne doit PAS compter comme 0.
        with tempfile.TemporaryDirectory() as td:
            baseline = Path(td) / "baseline.json"
            self._run(td, baseline, ["--write"])
            _, art = self._run(td, baseline)
            (art / "visual-diff.json").unlink()
            rc, _ = self._run(td, baseline)
            self.assertEqual(rc, 0)

    def test_visual_diff_noise_allows_one_view_over_threshold(self):
        # 7 vues, 1 au-delà du seuil -> score 85.71 >= 100 - bruit(15) -> passe
        with tempfile.TemporaryDirectory() as td:
            baseline = Path(td) / "baseline.json"
            self._run(td, baseline, ["--write"])
            _, art = self._run(td, baseline)
            views = [{"view": f"v{i}", "pct": 0.0} for i in range(6)]
            views.append({"view": "v6", "pct": 2.0})
            (art / "visual-diff.json").write_text(
                json.dumps({"threshold_pct": 0.5, "views": views}), encoding="utf-8")
            rc, _ = self._run(td, baseline)
            self.assertEqual(rc, 0)

    def test_visual_diff_two_views_over_threshold_fail(self):
        # 7 vues, 2 au-delà du seuil -> score 71.43 < 100 - 15 -> régression
        with tempfile.TemporaryDirectory() as td:
            baseline = Path(td) / "baseline.json"
            marker = Path(td) / "regression"
            self._run(td, baseline, ["--write"])
            _, art = self._run(td, baseline)
            views = [{"view": f"v{i}", "pct": 0.0} for i in range(5)]
            views += [{"view": "v5", "pct": 2.0}, {"view": "v6", "pct": 3.0}]
            (art / "visual-diff.json").write_text(
                json.dumps({"threshold_pct": 0.5, "views": views}), encoding="utf-8")
            rc, _ = self._run(td, baseline, ["--marker", str(marker)])
            self.assertEqual(rc, 1)
            self.assertIn("visual-diff", marker.read_text(encoding="utf-8"))

    def test_tolerance_adds_margin(self):
        with tempfile.TemporaryDirectory() as td:
            baseline = Path(td) / "baseline.json"
            self._run(td, baseline, ["--write"])
            _, art = self._run(td, baseline)
            (art / "i18n.json").write_text(json.dumps({"ok": False}), encoding="utf-8")
            rc, _ = self._run(td, baseline, ["--tolerance", "100"])
            self.assertEqual(rc, 0)

    def test_no_baseline_no_ratchet(self):
        with tempfile.TemporaryDirectory() as td:
            art = Path(td) / "art"; art.mkdir()
            rc = uxdx.main(["--artifacts", str(art), "--baseline", str(Path(td) / "nope.json"), "--dist", ""])
            self.assertEqual(rc, 0)

    def test_history_appends_jsonl(self):
        with tempfile.TemporaryDirectory() as td:
            hist = Path(td) / "h.jsonl"
            rc, _ = self._run(td, Path(td) / "b.json", ["--history", str(hist), "--ref", "abc"])
            self.assertEqual(rc, 0)
            self._run(td, Path(td) / "b.json", ["--history", str(hist), "--ref", "def"])
            lines = hist.read_text(encoding="utf-8").strip().splitlines()
            self.assertEqual(len(lines), 2)
            rec = json.loads(lines[0])
            self.assertEqual(rec["ref"], "abc")
            self.assertEqual(rec["global"], 100.0)

    def test_report_markdown(self):
        with tempfile.TemporaryDirectory() as td:
            rep = Path(td) / "r.md"
            rc, _ = self._run(td, Path(td) / "b.json", ["--report", str(rep)])
            self.assertEqual(rc, 0)
            md = rep.read_text(encoding="utf-8")
            self.assertIn("| UX |", md)
            self.assertIn("| **Global** |", md)
            self.assertIn("axe", md)


class TestBundleBudgetJson(unittest.TestCase):
    def test_json_flag_writes_bytes(self):
        with tempfile.TemporaryDirectory() as td:
            dist = Path(td) / "dist" / "assets"; dist.mkdir(parents=True)
            (dist / "a.js").write_bytes(b"x" * 1000)
            (Path(td) / "dist" / "index.html").write_text('<script src="/assets/a.js"></script>', encoding="utf-8")
            out = Path(td) / "b.json"
            r = subprocess.run(
                [sys.executable, str(ROOT / "tools" / "bundle-budget.py"), "--dir", str(Path(td) / "dist"), "--json", str(out)],
                capture_output=True, text=True,
            )
            self.assertEqual(r.returncode, 0, r.stderr)
            data = json.loads(out.read_text(encoding="utf-8"))
            self.assertIn("first_screen_gzip_bytes", data)
            self.assertGreater(data["first_screen_gzip_bytes"], 0)


if __name__ == "__main__":
    unittest.main()
