#!/usr/bin/env python3
"""Nightly archives are signed with minisign before publication (#530).

The updater refuses a nightly archive without a valid `.minisig`, so the
publishing job must sign every archive before the release step, read the key
from a secret only, and cross-check against the public key embedded in the
updater (read with the same pattern as the workflow).

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`).
"""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NIGHTLY = ROOT / ".github" / "workflows" / "nightly.yml"
VERIFY_RS = ROOT / "crates" / "auris-updater" / "src" / "verify.rs"
# Same expression as the `sed` of the signing step.
PUBKEY_LINE = re.compile(r'NIGHTLY_MINISIGN_PUBLIC_KEY: &str = "(.*)";')


class NightlyMinisignTest(unittest.TestCase):
    def setUp(self):
        self.text = NIGHTLY.read_text(encoding="utf-8")

    def test_signs_before_publishing(self):
        sign = self.text.find("minisign -S")
        publish = self.text.find("uses: softprops/action-gh-release")
        self.assertGreater(sign, 0, "no minisign signing step")
        self.assertLess(sign, publish, "archives must be signed before the release step")
        self.assertIn("minisign -V -P", self.text, "signature not checked against the embedded key")
        # The updater compares the trusted `file:` field with the asset name.
        self.assertIn('-t "file:${f##*/}"', self.text, "trusted comment must name the archive")

    def test_minisign_installed_without_secrets(self):
        install = self.text.find("apt-get install -y minisign")
        sign_step = self.text.find("MINISIGN_SECRET_KEY: ${{ secrets.")
        self.assertGreater(install, 0)
        self.assertLess(install, sign_step, "minisign must be installed in a step without secrets")

    def test_key_comes_from_secret_and_is_removed(self):
        self.assertIn("${{ secrets.MINISIGN_SECRET_KEY }}", self.text)
        self.assertIn("trap 'rm -f \"$key\"' EXIT", self.text)
        self.assertIn("umask 077", self.text)

    def test_embedded_public_key_line_matches_workflow_pattern(self):
        rust = VERIFY_RS.read_text(encoding="utf-8")
        self.assertEqual(len(PUBKEY_LINE.findall(rust)), 1, "exactly one embedded public key")
        self.assertIn('NIGHTLY_MINISIGN_PUBLIC_KEY: &str = "\\(.*\\)";', self.text)


if __name__ == "__main__":
    unittest.main()
