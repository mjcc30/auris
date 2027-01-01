#!/usr/bin/env python3
"""tools/ci-changed.sh selects the CI jobs of a changed file (#1045).

A pull request with only install.sh or uninstall.sh ran no test of the scripts.
The real script runs here in a throwaway git repository.

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`).
"""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "ci-changed.sh"
BASH = shutil.which("bash")
# The bash.exe of System32 or WindowsApps starts WSL: it runs in another
# system, with other paths. Count it as no bash at all.
if BASH and Path(BASH).parent.name.lower() in ("system32", "windowsapps"):
    BASH = None


@unittest.skipUnless(BASH and shutil.which("git"), "needs git and a bash that is not WSL")
class CiChangedTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(tmp.cleanup)
        self.output = Path(tmp.name) / "output"
        self.repo = Path(tmp.name) / "repo"
        self.repo.mkdir()
        # No GIT_* or GITHUB_* of the caller: a hook or the CI job sets its own.
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "GITHUB_"))}
        self.env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        self.git("init", "-q")
        self.commit("base")

    def git(self, *args):
        identity = ["-c", "user.name=Test", "-c", "user.email=test@example.com"]
        subprocess.run(["git", *identity, *args], cwd=self.repo, env=self.env, check=True, capture_output=True)

    def commit(self, name):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("changed\n", encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", name)

    def flags(self, event):
        """The flags the script sets to true for the last commit."""
        self.output.write_text("", encoding="utf-8")
        env = {**self.env, **event, "GITHUB_OUTPUT": self.output.as_posix()}
        subprocess.run([BASH, SCRIPT.as_posix()], cwd=self.repo, env=env, check=True, capture_output=True, timeout=30)
        lines = [line.split("=") for line in self.output.read_text(encoding="utf-8").splitlines()]
        self.assertEqual([name for name, _ in lines], ["code", "ui", "docs", "ci", "tools", "pkg", "store"])
        return {name for name, value in lines if value == "true"}

    def test_one_changed_file(self):
        cases = {
            "install.sh": {"tools"},
            "uninstall.sh": {"tools"},
            "packaging/auris-self-install": {"pkg", "tools"},
            "packaging/rpm/auris.spec": {"pkg"},
            "packaging/nix/flake.nix": {"pkg", "tools"},
            ".github/projections/auris-api-surface/extract.py": {"tools"},
            "README.md": {"docs"},
            "crates/auris-core/src/lib.rs": {"code"},
            "crates/auris-store/src/port.rs": {"code", "store"},
            # a new route needs a mock: tools/test_check_mock_routes.py (#623)
            "crates/auris-web/src/fs/mod.rs": {"code", "tools"},
            "crates/auris-web/tests/api_fs.rs": {"code"},
        }
        for name, expected in cases.items():
            self.git("update-ref", "refs/remotes/origin/main", "HEAD")
            self.commit(name)
            with self.subTest(name, event="pull_request"):
                event = {"GITHUB_EVENT_NAME": "pull_request", "GITHUB_BASE_REF": "main"}
                self.assertEqual(self.flags(event), expected)
            with self.subTest(name, event="push"):
                self.assertEqual(self.flags({"GITHUB_EVENT_NAME": "push"}), expected)


if __name__ == "__main__":
    unittest.main()
