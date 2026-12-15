#!/usr/bin/env python3
"""Tests for tools/mutants-ratchet.py (#544 — --out scans a reports/ dir recursively).

Run: python3 -m unittest discover -s tools -p 'test_*.py' -v
"""

import importlib.util
import json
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


ratchet = load("mutants_ratchet", "tools/mutants-ratchet.py")


def write_outcomes(d: Path, package: str = "auris-core", summaries=("CaughtMutant",)) -> None:
    d.mkdir(parents=True, exist_ok=True)
    outcomes = [
        {"scenario": {"Mutant": {"package": package}}, "summary": s} for s in summaries
    ]
    (d / "outcomes.json").write_text(json.dumps({"outcomes": outcomes}), encoding="utf-8")


def write_baseline(p: Path) -> None:
    p.write_text(
        json.dumps(
            {
                "version": 1,
                "overall": {"caught": 10, "missed": 0, "other": 0},
                "packages": {"auris-core": {"caught": 10, "missed": 0, "other": 0}},
            }
        ),
        encoding="utf-8",
    )


class ScopedRunTest(unittest.TestCase):
    def test_scoped_run_is_judged_by_its_effect_on_the_package_score(self):
        # PR #583: one surviving in-diff mutant in `auris` read as 0 % < 33.3 %.
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "mutants.out"
            write_outcomes(out, package="auris", summaries=("MissedMutant",))
            baseline = Path(tmp) / "baseline.json"
            baseline.write_text(
                json.dumps({"version": 1, "packages": {"auris": {"caught": 28, "missed": 56, "other": 0}}}),
                encoding="utf-8",
            )
            argv = sys.argv
            try:
                # 28 / 85 = 32.9 %: within tolerance of 33.3 % -> OK
                sys.argv = ["mutants-ratchet.py", "--out", str(out), "--baseline", str(baseline)]
                self.assertEqual(ratchet.main(), 0)
                # many survivors still sink the package score -> regression
                write_outcomes(out, package="auris", summaries=("MissedMutant",) * 5)
                self.assertEqual(ratchet.main(), 1)
                # a full run is compared as is: 0 % < 33.3 %
                write_outcomes(out, package="auris", summaries=("MissedMutant",))
                sys.argv += ["--full"]
                self.assertEqual(ratchet.main(), 1)
            finally:
                sys.argv = argv


class ExpandOutDirsTest(unittest.TestCase):
    def test_scans_reports_recursively_all_layouts_544(self):
        with tempfile.TemporaryDirectory() as tmp:
            reports = Path(tmp) / "reports"
            write_outcomes(reports)  # v7 merge layout: reports/outcomes.json
            write_outcomes(reports / "mutants-report-scoped-auris-0")  # per-artifact dir
            write_outcomes(reports / "mutants-report-scoped-x-1" / "mutants.out")  # legacy
            (reports / "README.md").write_text("decoy", encoding="utf-8")
            found = ratchet.expand_out_dirs([reports])
            self.assertEqual(
                sorted(p.relative_to(reports).as_posix() for p in found),
                [".", "mutants-report-scoped-auris-0", "mutants-report-scoped-x-1/mutants.out"],
            )
            # a plain mutants.out dir is kept as-is
            single = Path(tmp) / "mutants.out"
            write_outcomes(single)
            self.assertEqual(ratchet.expand_out_dirs([single]), [single])
            # a missing default stays loud (load_counts raises)
            with self.assertRaises(SystemExit):
                ratchet.load_counts(Path(tmp) / "nope")

    def test_main_accepts_reports_dir_544(self):
        with tempfile.TemporaryDirectory() as tmp:
            reports = Path(tmp) / "reports"
            write_outcomes(reports / "mutants-report-scoped-a-0")
            write_outcomes(reports / "mutants-report-scoped-a-1")
            baseline = Path(tmp) / "baseline.json"
            write_baseline(baseline)
            argv = sys.argv
            try:
                # no regression vs baseline -> 0
                sys.argv = ["mutants-ratchet.py", "--out", str(reports), "--baseline", str(baseline)]
                self.assertEqual(ratchet.main(), 0)
                # one missed mutant drops the score below baseline -> 1
                write_outcomes(reports / "mutants-report-scoped-a-0", summaries=("CaughtMutant", "MissedMutant"))
                self.assertEqual(ratchet.main(), 1)
                # empty outcomes (0 mutant in scope, --in-diff tests-only PR) -> 0
                write_outcomes(reports / "mutants-report-scoped-a-0", summaries=())
                write_outcomes(reports / "mutants-report-scoped-a-1", summaries=())
                self.assertEqual(ratchet.main(), 0)
            finally:
                sys.argv = argv
            # a reports dir with NO outcomes.json at all is a loud error, not a silent OK
            empty = Path(tmp) / "empty-reports"
            empty.mkdir()
            try:
                sys.argv = ["mutants-ratchet.py", "--out", str(empty), "--baseline", str(baseline)]
                with self.assertRaises(SystemExit):
                    ratchet.main()
            finally:
                sys.argv = argv


if __name__ == "__main__":
    unittest.main()
