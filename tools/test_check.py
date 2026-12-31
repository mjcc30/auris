#!/usr/bin/env python3
"""Tests for tools/check.py (#681): which checks run for which changed files.

Run: python3 -m unittest discover -s tools -p 'test_*.py' -v
"""

import importlib.util
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("check", ROOT / "tools" / "check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


def labels(steps):
    return [label for label, _, _ in steps]


class AreasTest(unittest.TestCase):
    def test_rust_paths(self):
        for f in ["crates/auris-core/src/lib.rs", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "fuzz/x.rs"]:
            self.assertEqual(check.areas([f]), {"rust"}, f)

    def test_other_areas(self):
        self.assertEqual(check.areas(["ui/src/App.tsx"]), {"ui"})
        self.assertEqual(check.areas(["tools/check.py"]), {"tools"})
        self.assertEqual(check.areas(["docs/en/API.md", "mkdocs.yml", "AGENTS.md"]), {"docs"})

    def test_tools_markdown_is_tools_not_docs(self):
        # Same precedence as ci-changed.sh: the first matching case wins.
        self.assertEqual(check.areas(["tools/README.md"]), {"tools"})

    def test_git_hooks_run_the_tools_tests(self):
        self.assertEqual(check.areas([".githooks/pre-commit"]), {"tools"})

    def test_workflows_run_the_tools_tests(self):
        # tools/test_*.py guard the workflows: a PR changing only one must run them.
        changed = (check.ROOT / "tools" / "ci-changed.sh").read_text(encoding="utf-8")
        self.assertRegex(changed, r"(?m)^\s*\.github/workflows/\*\|\.gitlab-ci\.yml\) ci=true; tools=true")
        for f in [".github/workflows/release.yml", ".gitlab-ci.yml"]:
            self.assertEqual(check.areas([f]), {"tools"}, f)

    def test_install_scripts_run_the_tools_tests(self):
        for f in ["install.sh", "uninstall.sh", "packaging/auris-self-install", "packaging/auris-self-install.sudoers"]:
            self.assertEqual(check.areas([f]), {"tools"}, f)

    def test_web_sources_run_the_route_gate(self):
        # Same as ci-changed.sh: a new route needs a mock (#623).
        self.assertEqual(check.areas(["crates/auris-web/src/fs/mod.rs"]), {"rust", "tools"})
        self.assertEqual(check.areas(["crates/auris-web/tests/api_fs.rs"]), {"rust"})

    def test_unrelated_paths(self):
        self.assertEqual(check.areas(["packaging/deb/control", ""]), set())


class PlanTest(unittest.TestCase):
    def test_projections_always_run_last(self):
        steps = check.plan(set(), ["a", "b"])
        self.assertEqual(labels(steps), ["projections a", "projections b"])
        self.assertEqual(steps[0][2], ["projections", "check", "-p", "a", "--trust", "--no-render"])

    def test_areas_in_fixed_order(self):
        steps = labels(check.plan({"docs", "rust"}, []))
        self.assertEqual(steps, ["cargo fmt", "cargo clippy", "cargo test", "mkdocs"])

    def test_clippy_denies_warnings(self):
        clippy = next(cmd for label, _, cmd in check.plan({"rust"}, []) if label == "cargo clippy")
        self.assertEqual(clippy[-2:], ["-D", "warnings"])

    def test_ui_checks_run_in_ui_folder(self):
        cwds = {label: cwd for label, cwd, _ in check.plan({"ui"}, [])}
        self.assertEqual(cwds["tsc"], "ui")
        self.assertEqual(cwds["i18n audit"], ".")


class ProjectionIdsTest(unittest.TestCase):
    def test_only_folders_with_a_definition(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp) / ".github" / "projections"
            for name, has_def in [("b-map", True), ("a-map", True), ("notes", False)]:
                (base / name).mkdir(parents=True)
                if has_def:
                    (base / name / "projection.json").write_text("{}")
            self.assertEqual(check.projection_ids(Path(tmp)), ["a-map", "b-map"])

    def test_repository_projections(self):
        self.assertIn("auris-cargo-workspace", check.projection_ids())


if __name__ == "__main__":
    unittest.main()
