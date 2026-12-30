#!/usr/bin/env python3
"""packaging/nix/update-nix.py rewrites flake.nix, or fails (#989).

It looked for `version` and `tag` with another indentation than the flake's,
replaced nothing and said it had: the hashes of a stable release would have
been paired with the nightly address.

No network: the download of an archive is replaced by a made-up hash.

Run: python3 -m unittest discover -s tools -p 'test_*.py' -v
"""

import contextlib
import hashlib
import importlib.util
import io
import re
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import check

ROOT = Path(__file__).resolve().parent.parent
FLAKE = (ROOT / "packaging" / "nix" / "flake.nix").read_text(encoding="utf-8")

spec = importlib.util.spec_from_file_location("update_nix", ROOT / "packaging" / "nix" / "update-nix.py")
update_nix = importlib.util.module_from_spec(spec)
spec.loader.exec_module(update_nix)


def fake_sha(url):
    return hashlib.sha256(url.encode()).hexdigest()


class UpdateNixTest(unittest.TestCase):
    def run_script(self, tag, flake=FLAKE):
        """Exit code and new text of the flake."""
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "flake.nix"
            path.write_bytes(flake.encode("utf-8"))
            with (
                mock.patch.object(update_nix, "FLAKE", str(path)),
                mock.patch.object(update_nix, "sha256_of", fake_sha),
                mock.patch.object(update_nix, "workspace_version", lambda: "9.9.9"),
                mock.patch("urllib.request.urlopen", side_effect=AssertionError("network")),
                mock.patch("sys.argv", ["update-nix.py", tag]),
                contextlib.redirect_stdout(io.StringIO()),
                contextlib.redirect_stderr(io.StringIO()),
            ):
                code = update_nix.main()
            return code, path.read_bytes().decode("utf-8")

    def assert_points_to(self, flake, tag, version):
        self.assertEqual(re.findall(r'^\s*version = "(.*)";', flake, re.M), [version])
        self.assertEqual(re.findall(r'^\s*tag = "(.*)";', flake, re.M), [tag])
        hashes = dict(re.findall(r'file = "(.*)";\n\s*sha256 = "(.*)";', flake))
        base = f"https://github.com/{update_nix.REPO}/releases/download/{tag}"
        self.assertEqual(hashes, {f: fake_sha(f"{base}/{f}") for f in update_nix.ASSETS.values()})

    def test_a_release_tag_is_written_with_its_hashes(self):
        code, flake = self.run_script("v9.8.7")
        self.assertEqual(code, 0)
        self.assert_points_to(flake, "v9.8.7", "9.8.7")
        self.assertNotIn("\r", flake, "the file keeps its line endings, on Windows too")

    def test_the_nightly_takes_the_version_of_the_code(self):
        code, flake = self.run_script("nightly")
        self.assertEqual(code, 0)
        self.assert_points_to(flake, "nightly", "9.9.9")

    def test_it_fails_and_writes_nothing_when_a_line_is_not_found(self):
        for found, renamed in (
            (" version = ", " pkgVersion = "),
            (" tag = ", " releaseTag = "),
            ("aarch64-linux = {", "arm-linux = {"),
        ):
            with self.subTest(found.strip()):
                self.assertIn(found, FLAKE)
                broken = FLAKE.replace(found, renamed)
                code, flake = self.run_script("v9.8.7", broken)
                self.assertNotEqual(code, 0)
                self.assertEqual(flake, broken)

    def test_a_change_of_the_flake_runs_these_tests(self):
        self.assertEqual(check.areas(["packaging/nix/flake.nix"]), {"tools"})


if __name__ == "__main__":
    unittest.main()
