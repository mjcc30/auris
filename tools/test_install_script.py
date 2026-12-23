#!/usr/bin/env python3
"""install.sh downloads only what the release workflows publish (#982).

The script stopped half-way on x86_64: it asked for a yt-dlp file that is not
published. It also refused armv7l, although an armv7 archive is published.

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`). The script
itself is never run here: it installs on the machine that runs it.
"""

import re
import unittest
from pathlib import Path

from test_release_publish_guard import split_workflow

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = (ROOT / "install.sh").read_text(encoding="utf-8")
WORKFLOWS = ("nightly.yml", "release.yml")
TARGET = "${{ matrix.target }}"


def build_job(name):
    text = (ROOT / ".github" / "workflows" / name).read_text(encoding="utf-8")
    return split_workflow(text)[1]["build"]


def published_linux_targets(name):
    return set(re.findall(r"^ +- target: (\S+-linux-\S+)$", build_job(name), flags=re.M))


def accepted_targets():
    """`uname -m` value -> target triple, from the script's `case` arms."""
    arms = re.findall(r'^ +([\w|]+)\) +asset_arch="([\w-]+)"', SCRIPT, flags=re.M)
    return {machine: target for machines, target in arms for machine in machines.split("|")}


class InstallScriptTest(unittest.TestCase):
    def test_accepts_every_published_linux_build(self):
        accepted = accepted_targets()
        for machine in ("x86_64", "aarch64", "armv7l"):
            self.assertIn(machine, accepted)
        for name in WORKFLOWS:
            self.assertEqual(set(accepted.values()), published_linux_targets(name), name)

    def test_downloads_the_published_names(self):
        archive = re.search(r'^asset="(.+)"$', SCRIPT, flags=re.M).group(1)
        checksums = re.search(r'\$base/(checksums-[^"]+)"', SCRIPT).group(1)
        for name in WORKFLOWS:
            job = build_job(name)
            for target in accepted_targets().values():
                for wanted in (archive, checksums):
                    wanted = wanted.replace("$BIN_NAME", "auris").replace("$asset_arch", target)
                    template = wanted.replace(target, TARGET)
                    self.assertIn(f'"{template}"', job, f"{name} does not publish {wanted}")

    def test_downloads_releases_of_this_repository_only(self):
        """yt-dlp is fetched by Auris itself, with its checksum (#832)."""
        self.assertEqual(set(re.findall(r"github\.com/([^\s\"']+?)/releases", SCRIPT)), {"$REPO"})

    def test_apt_get_leaves_the_piped_script_alone(self):
        """`curl ... | sudo bash`: apt-get read the rest of the script from
        stdin, and the install ended half-way with status 0."""
        calls = re.findall(r"^ *apt-get .*$", SCRIPT, flags=re.M)
        self.assertTrue(calls)
        for call in calls:
            self.assertTrue(call.endswith("</dev/null"), call.strip())

    def test_auris_fetches_yt_dlp_for_every_accepted_build(self):
        source = (ROOT / "crates/auris-sources/src/ytdlp/mod.rs").read_text(encoding="utf-8")
        for target in accepted_targets().values():
            arch = "arm" if target.startswith("armv7") else target.split("-")[0]
            self.assertIn(f'("linux", "{arch}") => Some(', source, target)


if __name__ == "__main__":
    unittest.main()
