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

    def test_stable_release_build_is_given_its_commit(self):
        """#965: a tag checkout describes itself as the bare tag, which names no
        commit, so the build could never be compared with a nightly."""
        steps = re.split(r"^      - ", jobs_of("release.yml")["build"], flags=re.M)
        builds = [i for i, s in enumerate(steps) if "cargo build" in s]
        self.assertEqual(len(builds), 1, "release.yml: expected one build step")
        # HEAD is the compiled commit; an annotated tag has its own object sha.
        # Two lines, so that a failing git stops the job.
        given = re.compile(r'rev="\$\(git rev-parse HEAD\)"\n\s+echo "GIT_REV=\$rev" >> "\$GITHUB_ENV"')
        stamps = [i for i, s in enumerate(steps) if given.search(s)]
        self.assertEqual(len(stamps), 1, "release.yml: GIT_REV is not set from the checked out commit")
        self.assertLess(stamps[0], builds[0])
        step = steps[stamps[0]]
        self.assertNotIn("if:", step, "every target needs its commit")
        self.assertIn("shell: bash", step, "the Windows runner defaults to pwsh")
        for crate in ("auris", "auris-web"):
            script = (WORKFLOWS.parent.parent / "crates" / crate / "build.rs").read_text(encoding="utf-8")
            self.assertIn('env::var("GIT_REV")', script, crate)

    def test_only_the_stable_release_build_follows_the_stable_channel(self):
        """#971: the updater reads the variable at compile time; a nightly or a
        Docker build without it keeps the nightly default."""
        steps = re.split(r"^      - ", jobs_of("release.yml")["build"], flags=re.M)
        build = next(s for s in steps if "cargo build" in s)
        self.assertRegex(build, r"\n        env:\n(?:          .*\n)*          AURIS_DEFAULT_CHANNEL: stable\n")
        root = WORKFLOWS.parent.parent
        updater = (root / "crates/auris-updater/src/lib.rs").read_text(encoding="utf-8")
        self.assertIn('option_env!("AURIS_DEFAULT_CHANNEL")', updater)
        # CI compiles the Rust tests without the variable: they cannot see a fixed default here.
        config = (root / "crates/auris/src/config/mod.rs").read_text(encoding="utf-8")
        self.assertIn("update_channel: auris_updater::UpdateChannel::default().as_str().into()", config)
        for other in (WORKFLOWS / "nightly.yml", WORKFLOWS / "docker.yml", root / "Dockerfile"):
            self.assertNotIn("AURIS_DEFAULT_CHANNEL", other.read_text(encoding="utf-8"), other.name)

    def test_nightly_release_names_its_commit_and_the_date_of_it(self):
        """#971: `commit: <sha> <unix date>` on one line. Builds older than #971
        read the first 8 characters and hide the whole line from the notes."""
        steps = re.split(r"^      - ", jobs_of("nightly.yml")["release"], flags=re.M)
        given = re.compile(r'date="\$\(git show -s --format=%ct HEAD\)"\n\s+echo "date=\$date" >> "\$GITHUB_OUTPUT"')
        dates = [i for i, s in enumerate(steps) if given.search(s) and "id: commit\n" in s]
        publish = [i for i, s in enumerate(steps) if "uses: softprops/action-gh-release" in s]
        self.assertEqual((len(dates), len(publish)), (1, 1))
        self.assertLess(dates[0], publish[0])
        self.assertIn("\n            commit: ${{ github.sha }} ${{ steps.commit.outputs.date }}\n", steps[publish[0]])

    def test_stable_release_publishes_per_target_checksums(self):
        release = jobs_of("release.yml")["release"]
        self.assertRegex(release, r"cp checksums/\* artifacts/")


if __name__ == "__main__":
    unittest.main()
