#!/usr/bin/env python3
"""The published Linux programs start on Debian 12, glibc 2.36 (#1223).

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`).
"""

import re
import unittest
from pathlib import Path

from check_glibc import check
from test_release_publish_guard import split_workflow

WORKFLOWS = Path(__file__).resolve().parent.parent / ".github" / "workflows"


def readelf(version, flags):
    """The "Version needs" lines of `readelf -V --wide`."""
    return (
        "  000000: Version: 1  File: libc.so.6  Cnt: 2\n"
        "  0x0010:   Name: GLIBC_2.17  Flags: none  Version: 3\n"
        f"  0x0020:   Name: GLIBC_{version}  Flags: {flags}  Version: 2\n"
    )


class Glibc(unittest.TestCase):
    def test_a_required_newer_glibc_is_refused(self):
        self.assertEqual(check(readelf("2.39", "none")), (["2.39"], []))

    def test_a_weak_newer_glibc_is_accepted_and_reported(self):
        self.assertEqual(check(readelf("2.39", "WEAK")), ([], ["2.39"]))

    def test_the_glibc_of_debian_12_and_older_are_accepted(self):
        for version in ("2.34", "2.36"):
            self.assertEqual(check(readelf(version, "none")), ([], []), version)

    def test_an_output_naming_no_glibc_is_refused(self):
        with self.assertRaises(ValueError):
            check("No version information found in this file.\n")


class Workflows(unittest.TestCase):
    def test_linux_programs_are_built_on_debian_12_then_checked(self):
        for name in ("release.yml", "nightly.yml"):
            build = split_workflow((WORKFLOWS / name).read_text(encoding="utf-8"))[1]["build"]
            legs = re.split(r"(?m)^          - target: ", build)[1:]
            linux = [leg for leg in legs if "-linux-" in leg.split("\n")[0]]
            self.assertEqual(len(linux), 3, name)
            for leg in linux:
                self.assertIn("container: rust:1-bookworm\n", leg, name)
            self.assertIn("\n    container: ${{ matrix.container || '' }}\n", build, name)
            self.assertLess(build.index("cargo build"), build.index("python3 tools/check_glibc.py "), name)


if __name__ == "__main__":
    unittest.main()
