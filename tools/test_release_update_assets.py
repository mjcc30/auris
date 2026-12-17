#!/usr/bin/env python3
"""Releases publish what the self-updater downloads (#738).

`auris-updater` fetches, for its own target triple, `auris-<target>.tar.gz`
and `checksums-<target>.txt` from the release, then looks up the archive
with `<hex>  <name>` lines. Three ways a release broke that:

- the stable Windows build published only a `.zip`;
- the stable release published only the concatenated `checksums.txt`;
- `sha256sum` on the Windows runner writes `<hex> *<name>` (binary mode),
  which the updater's parser does not accept.

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`).
"""

import re
import unittest
from pathlib import Path

from test_release_publish_guard import split_workflow

WORKFLOWS = Path(__file__).resolve().parent.parent / ".github" / "workflows"


def jobs_of(name):
    return split_workflow((WORKFLOWS / name).read_text(encoding="utf-8"))[1]


class ReleaseUpdateAssetsTest(unittest.TestCase):
    def test_target_checksums_drop_the_binary_mode_marker(self):
        for name in ("nightly.yml", "release.yml"):
            text = (WORKFLOWS / name).read_text(encoding="utf-8")
            lines = [l for l in text.splitlines() if "sha256sum" in l and "checksums-${{ matrix.target }}" in l]
            self.assertTrue(lines, f"{name}: no per-target checksum line")
            for line in lines:
                self.assertIn("sed 's/ \\*/  /'", line, f"{name}: {line.strip()}")

    def test_stable_windows_build_also_packs_a_tar_gz(self):
        build = jobs_of("release.yml")["build"]
        self.assertRegex(build, r'tar -czf "\$tgz" -C .+ auris\.exe')
        self.assertIn('tgz="auris-${{ matrix.target }}.tar.gz"', build)
        # both archives reach the release and the installer job
        self.assertIn("path: auris-${{ matrix.target }}.*", build)

    def test_stable_release_publishes_per_target_checksums(self):
        release = jobs_of("release.yml")["release"]
        self.assertRegex(release, r"cp checksums/\* artifacts/")


if __name__ == "__main__":
    unittest.main()
