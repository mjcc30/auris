#!/usr/bin/env python3
"""Third-party actions are pinned to a full commit SHA (#595).

A moving tag (`@v3`, `@stable`) can be repointed by whoever controls the
action's repository; a job holding `contents: write` would then run
foreign code (tj-actions, 2025). First-party `actions/*` and `github/*`
stay on tags. Dependabot (`github-actions` ecosystem) bumps the SHAs.

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`).
"""

import re
import unittest
from pathlib import Path

WORKFLOWS = Path(__file__).resolve().parent.parent / ".github" / "workflows"
FIRST_PARTY = ("actions/", "github/")
# shortcut: mutants.yml is owned by the cargo-mutants session; pin it there, then drop this.
PENDING = {"mutants.yml"}
USES = re.compile(r"^\s*(?:- )?uses:\s*([^\s@#]+)@([^\s#]+)")


def unpinned(text):
    out = []
    for lineno, line in enumerate(text.splitlines(), start=1):
        m = USES.match(line)
        if m and not m.group(1).startswith(FIRST_PARTY) and not re.fullmatch(r"[0-9a-f]{40}", m.group(2)):
            out.append(f"{lineno}: {line.strip()}")
    return out


class ActionsPinnedTest(unittest.TestCase):
    def test_third_party_actions_pinned_by_sha(self):
        offenders = []
        for f in sorted(WORKFLOWS.glob("*.yml")):
            if f.name not in PENDING:
                offenders += [f"{f.name}:{o}" for o in unpinned(f.read_text(encoding="utf-8"))]
        self.assertEqual(offenders, [], "pin these actions to a commit SHA:\n" + "\n".join(offenders))

    def test_unpinned_detects_tags_and_accepts_shas(self):
        sha = "a" * 40
        text = (f"      - uses: foo/bar@v2\n      - uses: foo/bar@{sha} # v2\n"
                "      - uses: actions/checkout@v6\n        uses: docker/x@v1\n")
        self.assertEqual(unpinned(text), ["1: - uses: foo/bar@v2", "4: uses: docker/x@v1"])


if __name__ == "__main__":
    unittest.main()
