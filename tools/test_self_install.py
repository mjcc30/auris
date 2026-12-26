#!/usr/bin/env python3
"""packaging/auris-self-install, the root helper of the self-update (#984).

It refused every stable release (it only knew the nightly checksums), and
checked an archive in a folder of the service, then opened that file again: the
service could swap it in between and have root install anything.

The real helper runs here with a fake curl, uname, getconf and systemd; its
paths come from a configuration file in a temporary folder.

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`).
"""

import hashlib
import io
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

from test_install_script import BASH

ROOT = Path(__file__).resolve().parent.parent
HELPER = ROOT / "packaging" / "auris-self-install"
RULE = ROOT / "packaging" / "auris-self-install.sudoers"
SH = shutil.which("sh") if BASH else None
RELEASES = "https://github.com/mjcc30/auris/releases"
STABLE = f"{RELEASES}/latest/download"
NIGHTLY = f"{RELEASES}/download/nightly"
X86 = "x86_64-unknown-linux-gnu"
ARMV7 = "armv7-unknown-linux-gnueabihf"


def archive(program):
    """A release archive whose `auris` holds `program`."""
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w:gz") as tar:
        entry = tarfile.TarInfo("auris")
        entry.size = len(program)
        tar.addfile(entry, io.BytesIO(program))
    return out.getvalue()


@unittest.skipUnless(SH, "needs a POSIX shell that is not WSL")
class SelfInstallTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        (self.dir / "bin").mkdir()
        (self.dir / "sums").mkdir()
        self.target = self.dir / "auris"
        self.target.write_bytes(b"old")
        self.staged = self.dir / "staged.tar.gz"
        self.fake("uname", "echo x86_64")
        self.fake("getconf", "echo 64")
        for name in ("systemctl", "systemd-run"):
            self.fake(name, f'echo "{name} $*" >> calls')
        # The last argument is the address; its answer is a file of `sums`.
        self.fake(
            "curl",
            # Only as the first argument does -q ignore the caller's .curlrc.
            '[ "$1" = -q ] || { echo "curl: reads .curlrc" >&2; exit 2; }\n'
            '[ -z "${CURL_CA_BUNDLE-}${SSL_CERT_FILE-}${SSL_CERT_DIR-}" ] || { echo "curl: other CA" >&2; exit 2; }\n'
            'for url in "$@"; do :; done\n'
            'echo "$url" >> asked\n'
            'name=$(echo "$url" | tr ":/" "__")\n'
            '[ -f "sums/$name" ] || { echo "curl: (22) 404" >&2; exit 22; }\n'
            'cat "sums/$name"',
        )

    def fake(self, name, code):
        path = self.dir / "bin" / name
        path.write_text(f"#!/bin/sh\n{code}\n", encoding="utf-8", newline="\n")
        path.chmod(0o755)

    def publish(self, release, data, triple=X86):
        name = f"{release}/checksums-{triple}.txt".replace(":", "_").replace("/", "_")
        line = f"{hashlib.sha256(data).hexdigest()}  auris-{triple}.tar.gz\n"
        (self.dir / "sums" / name).write_text(line, encoding="utf-8", newline="\n")

    def run_helper(self, *args, conf="", env=None):
        """Runs the helper in the temporary folder, which holds all it touches."""
        (self.dir / "update.conf").write_text(
            f'PATH="$PWD/bin:/usr/bin:/bin"\nSTAGING=staged.tar.gz\nTARGET=auris\n{conf}\n',
            encoding="utf-8",
            newline="\n",
        )
        source = HELPER.read_text(encoding="utf-8")
        self.assertEqual(source.count("CONF=/etc/auris/update.conf\n"), 1)
        source = source.replace("CONF=/etc/auris/update.conf\n", "CONF=./update.conf\n")
        (self.dir / "helper").write_text(source, encoding="utf-8", newline="\n")
        env = {**os.environ, **(env or {})}
        result = subprocess.run([SH, "helper", *args], cwd=self.dir, env=env, capture_output=True, timeout=60)
        return result.returncode, (result.stdout + result.stderr).decode(errors="replace")

    def lines(self, name):
        path = self.dir / name
        return path.read_text(encoding="utf-8").splitlines() if path.exists() else []

    def assert_installed(self, program, output):
        self.assertEqual(self.target.read_bytes(), program, output)
        self.assertEqual((self.dir / "auris.old").read_bytes(), b"old")
        self.assertFalse((self.dir / "auris.new").exists())

    def assert_untouched(self):
        self.assertEqual(self.target.read_bytes(), b"old")
        self.assertFalse((self.dir / "auris.old").exists())

    def test_the_latest_stable_release_is_accepted(self):
        self.staged.write_bytes(archive(b"stable"))
        self.publish(STABLE, self.staged.read_bytes())
        self.publish(NIGHTLY, archive(b"nightly"))
        code, output = self.run_helper()
        self.assertEqual(code, 0, output)
        self.assert_installed(b"stable", output)

    def test_the_nightly_is_accepted(self):
        self.staged.write_bytes(archive(b"nightly"))
        self.publish(STABLE, archive(b"stable"))
        self.publish(NIGHTLY, self.staged.read_bytes())
        code, output = self.run_helper()
        self.assertEqual(code, 0, output)
        self.assert_installed(b"nightly", output)

    def test_the_nightly_is_accepted_without_a_stable_release(self):
        self.staged.write_bytes(archive(b"nightly"))
        self.publish(NIGHTLY, self.staged.read_bytes())
        code, output = self.run_helper()
        self.assertEqual(code, 0, output)
        self.assert_installed(b"nightly", output)

    def test_any_other_archive_is_refused(self):
        self.staged.write_bytes(archive(b"evil"))
        self.publish(STABLE, archive(b"stable"))
        self.publish(NIGHTLY, archive(b"nightly"))
        code, output = self.run_helper()
        self.assertEqual(code, 68, output)
        self.assert_untouched()

    def test_no_official_checksum_is_a_refusal(self):
        self.staged.write_bytes(archive(b"stable"))
        code, output = self.run_helper()
        self.assertEqual(code, 67, output)
        self.assert_untouched()

    def test_tag_accepts_that_release_only(self):
        self.staged.write_bytes(archive(b"stable"))
        self.publish(STABLE, self.staged.read_bytes())
        self.publish(NIGHTLY, archive(b"nightly"))
        code, output = self.run_helper(conf="TAG=nightly")
        self.assertEqual(code, 68, output)
        self.assert_untouched()
        self.assertEqual(self.lines("asked"), [f"{NIGHTLY}/checksums-{X86}.txt"])

    def test_the_environment_does_not_choose_the_release(self):
        """Root's file does; a sudo without `env_reset` hands the caller's variables over."""
        source = HELPER.read_text(encoding="utf-8")
        unset = re.search(r"^unset (.+)$", source, flags=re.M)
        self.assertIsNotNone(unset)
        self.assertLessEqual({"REPO", "TAG", "TARGET", "STAGING", "SERVICE", "TRIPLE"}, set(unset.group(1).split()))
        self.assertLess(unset.start(), source.index('. "$CONF"'))

    def test_the_environment_does_not_change_tar_nor_the_certificates(self):
        """TAR_OPTIONS can run a command as root, another CA can vouch for false checksums (#1105)."""
        self.staged.write_bytes(archive(b"stable"))
        self.publish(STABLE, self.staged.read_bytes())
        for name, value in (
            ("TAR_OPTIONS", "--exclude=auris"),
            ("CURL_CA_BUNDLE", "evil.pem"),
            ("SSL_CERT_FILE", "evil.pem"),
            ("SSL_CERT_DIR", "evil"),
        ):
            with self.subTest(name):
                code, output = self.run_helper(env={name: value})
                self.assertEqual(code, 0, output)

    def test_any_argument_but_restart_is_refused(self):
        self.staged.write_bytes(archive(b"stable"))
        self.publish(STABLE, self.staged.read_bytes())
        for args in (("--nightly",), ("stable",), ("staged.tar.gz", "auris"), ("--restart", "ssh")):
            with self.subTest(args=args):
                code, output = self.run_helper(*args)
                self.assertEqual(code, 64, output)
                self.assert_untouched()
                self.assertEqual(self.lines("calls"), [])

    def test_an_archive_swapped_after_the_hash_is_not_installed(self):
        """The service owns the folder of the staged file."""
        good, evil = archive(b"stable"), archive(b"evil")
        (self.dir / "evil").write_bytes(evil)
        self.fake("sha256sum", '/usr/bin/sha256sum "$@"; cp evil staged.tar.gz')
        self.staged.write_bytes(good)
        self.publish(STABLE, good)
        self.publish(NIGHTLY, good)
        code, output = self.run_helper()
        self.assertEqual(self.staged.read_bytes(), evil)
        self.assertEqual(code, 0, output)
        self.assert_installed(b"stable", output)

    def test_a_32_bit_system_on_a_64_bit_kernel_is_armv7(self):
        self.fake("uname", "echo aarch64")
        self.fake("getconf", '[ "$1" = LONG_BIT ] && echo 32')
        self.staged.write_bytes(archive(b"armv7"))
        for release in (STABLE, NIGHTLY):
            self.publish(release, self.staged.read_bytes(), ARMV7)
        code, output = self.run_helper()
        self.assertEqual(code, 0, output)
        self.assert_installed(b"armv7", output)

    def test_restart_is_not_done_by_a_process_of_the_service(self):
        """It would be stopped with the service, before it answers."""
        code, output = self.run_helper("--restart")
        self.assertEqual(code, 0, output)
        (call,) = self.lines("calls")
        self.assertRegex(call, r"^systemd-run .*--on-active=1 .*AccuracySec=.* systemctl restart auris$")


class SudoersRuleTest(unittest.TestCase):
    def test_the_rule_names_the_exact_arguments(self):
        """#422: a command without arguments in a rule accepts any."""
        rules = [l for l in RULE.read_text(encoding="utf-8").splitlines() if l and not l.startswith("#")]
        helper = "/usr/local/sbin/auris-self-install"
        self.assertEqual(rules, [f'auris ALL=(root) NOPASSWD: {helper} "", {helper} --restart'])
        self.assertTrue(RULE.read_bytes().endswith(b"\n"))


if __name__ == "__main__":
    unittest.main()
