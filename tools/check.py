#!/usr/bin/env python3
"""One command for the checks AGENTS.md requires (#681).

Picks the checks from the files changed against origin/main, with the same
areas as tools/ci-changed.sh, runs them in order and stops at the first
failure. The projections checks run every time (AGENTS.md, rule 6).

  python tools/check.py          checks for the changed areas
  python tools/check.py --all    every check
  python tools/check.py --list   print the commands without running them
"""

import argparse
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PY = sys.executable

# area -> [(label, working dir relative to ROOT, command)]
CHECKS = {
    "rust": [
        ("cargo fmt", ".", ["cargo", "fmt", "--all", "--", "--check"]),
        ("cargo clippy", ".", ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]),
        ("cargo test", ".", ["cargo", "test", "--workspace"]),
    ],
    "ui": [
        ("tsc", "ui", ["npx", "--no-install", "tsc", "--noEmit"]),
        ("vitest + coverage", "ui", ["npm", "run", "test:coverage"]),
        ("knip", "ui", ["npx", "--yes", "knip"]),
        ("i18n audit", ".", [PY, "tools/i18n-audit.py"]),
    ],
    "tools": [
        ("tools tests", ".", [PY, "-m", "unittest", "discover", "-s", "tools", "-p", "test_*.py"]),
    ],
    "docs": [
        ("mkdocs", ".", ["mkdocs", "build", "--strict"]),
    ],
}
ORDER = ["rust", "ui", "tools", "docs"]
# where to get a tool that is missing from the PATH (same install as the CI workflows)
INSTALL = {
    "mkdocs": "pip install mkdocs-material mkdocs-static-i18n==1.3.1",
    "projections": "https://github.com/githubnext/projections/releases (then open a new terminal)",
}


def areas(files):
    """Areas touched by changed paths; mirrors the case list of tools/ci-changed.sh."""
    found = set()
    for f in files:
        if f.startswith("crates/") or f in ("Cargo.toml", "Cargo.lock") or f.startswith("rust-toolchain") or f.endswith(".rs"):
            found.add("rust")
            if f.startswith("crates/auris-web/src/"):  # a new route needs a mock
                found.add("tools")
        elif f.startswith(("tools/", ".githooks/", ".github/workflows/", "packaging/auris-self-install", "packaging/nix/")) or f in ("Dockerfile", ".dockerignore", ".gitlab-ci.yml", "install.sh", "uninstall.sh"):
            found.add("tools")
        elif f.startswith("ui/"):
            found.add("ui")
        elif f.startswith("docs/") or f == "mkdocs.yml" or f.endswith(".md"):
            found.add("docs")
    return found


def projection_ids(root=ROOT):
    base = root / ".github" / "projections"
    return sorted(p.parent.name for p in base.glob("*/projection.json"))


def plan(selected, ids):
    """The checks to run, in a stable order: areas first, projections last."""
    steps = [step for area in ORDER if area in selected for step in CHECKS[area]]
    steps += [(f"projections {i}", ".", ["projections", "check", "-p", i, "--trust", "--no-render"]) for i in ids]
    return steps


def git_lines(*args):
    out = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True)
    return [line for line in out.stdout.splitlines() if line]


def changed_files():
    # Committed on the branch, uncommitted, and new files (an untracked folder counts once).
    return set(
        git_lines("diff", "--name-only", "origin/main...HEAD")
        + git_lines("diff", "--name-only", "HEAD")
        + git_lines("ls-files", "--others", "--exclude-standard", "--directory")
    )


def run(steps):
    for label, cwd, cmd in steps:
        exe = shutil.which(cmd[0])
        if exe is None:
            print(f"FAIL {label}: `{cmd[0]}` not found on the PATH ({INSTALL.get(cmd[0], 'see docs/en/BUILD.md')})")
            return 1
        print(f"---- {label}: {' '.join(cmd)}", flush=True)
        start = time.monotonic()
        code = subprocess.run([exe, *cmd[1:]], cwd=ROOT / cwd).returncode
        took = time.monotonic() - start
        if code != 0:
            print(f"FAIL {label} (exit {code}, {took:.0f} s)")
            return code
        print(f"ok   {label} ({took:.0f} s)")
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--all", action="store_true", help="run every check, whatever changed")
    parser.add_argument("--list", action="store_true", help="print the commands without running them")
    args = parser.parse_args(argv)

    selected = set(ORDER) if args.all else areas(changed_files())
    steps = plan(selected, projection_ids())
    print(f"areas: {', '.join(a for a in ORDER if a in selected) or 'none'} + projections")
    if args.list:
        for label, cwd, cmd in steps:
            print(f"{label}: (cd {cwd} && {' '.join(cmd)})")
        return 0
    code = run(steps)
    if code == 0:
        print("all checks passed")
        if "ui" in selected:
            print("UI changed: also npm run build && npm run test:e2e, then before/after screenshots in the PR (AGENTS.md, rules 5-6)")
    return code


if __name__ == "__main__":
    sys.exit(main())
