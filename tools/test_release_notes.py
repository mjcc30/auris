#!/usr/bin/env python3
"""The page of a release holds its section of docs/en/CHANGELOG.md (#988).

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`).
"""

import re
import subprocess
import sys
import unittest
from pathlib import Path

from release_notes import section
from test_release_publish_guard import split_workflow

ROOT = Path(__file__).resolve().parent.parent
SAMPLE = """# Changelog

## 1.2.30

Not this one.

## 1.2.3

See the [notes](RELEASE-NOTES-0.9.0.md), the [readme](../../README.md#install),
the [top](#changelog) and [a site](https://example.org/x).

### Fixed

- One (#1).

## 1.2.2

Older.
"""


class ReleaseNotesTest(unittest.TestCase):
    def test_takes_the_section_of_the_version_only(self):
        notes = section(SAMPLE, "1.2.3")
        self.assertTrue(notes.startswith("See the [notes]"), notes)
        self.assertTrue(notes.endswith("### Fixed\n\n- One (#1).\n"), notes)
        self.assertEqual(section(SAMPLE, "1.2.2"), "Older.\n")

    def test_relative_links_point_to_the_files_of_the_tag(self):
        blob = "https://github.com/mjcc30/auris/blob/v1.2.3"
        notes = section(SAMPLE, "1.2.3")
        self.assertIn(f"[notes]({blob}/docs/en/RELEASE-NOTES-0.9.0.md)", notes)
        self.assertIn(f"[readme]({blob}/README.md#install)", notes)
        self.assertIn(f"[top]({blob}/docs/en/CHANGELOG.md#changelog)", notes)
        self.assertIn("[a site](https://example.org/x)", notes)

    def test_a_missing_or_empty_section_is_an_error(self):
        for changelog in (SAMPLE, "## 1.2.4\n\n## 1.2.3\n\nx\n"):
            with self.assertRaises(SystemExit) as stop:
                section(changelog, "1.2.4")
            self.assertIn("1.2.4", str(stop.exception))

    def test_command_prints_the_section_or_fails(self):
        def run(version):
            return subprocess.run([sys.executable, str(ROOT / "tools/release_notes.py"), version], capture_output=True)

        good = run("0.9.1")
        self.assertEqual(good.returncode, 0, good)
        self.assertIn(b"### Before you update\n", good.stdout.replace(b"\r\n", b"\n"))
        bad = run("99.0.0")
        self.assertEqual((bad.returncode, bad.stdout), (1, b""), bad)

    def test_the_workflow_checks_the_section_before_the_builds_and_publishes_it(self):
        jobs = split_workflow((ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8"))[1]
        self.assertRegex(jobs["version"], r"python3 tools/release_notes\.py \"\$\w+\" >> \"\$GITHUB_STEP_SUMMARY\"\n")
        release = jobs["release"]
        self.assertIn("\n    needs: [version, build, deb, rpm, installer-win, flatpak]\n", release)
        self.assertRegex(release, r"python3 tools/release_notes\.py \"\$VERSION\" > notes\.md\n")
        self.assertRegex(release, r"\n          body_path: notes\.md(\n|$)")
        self.assertNotIn("generate_release_notes", release)


if __name__ == "__main__":
    unittest.main()
