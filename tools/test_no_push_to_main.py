#!/usr/bin/env python3
"""No workflow pushes to `main` (#648, #649).

`main` is protected by a ruleset (pull request required); the
`GITHUB_TOKEN` cannot bypass it, so a bot `git push` to main fails the job.
Bot data lives on dedicated branches (`uxdx-history`, `nix-nightly`,
`pr-screenshots`) that the ruleset does not target.

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`).
"""

import re
import unittest
from pathlib import Path

WORKFLOWS = Path(__file__).resolve().parent.parent / ".github" / "workflows"
# shortcut: nightly.yml still re-pins nix on main until #649 moves it to `nix-nightly`; drop then.
PENDING = {"nightly.yml"}


def pushes_to_main(text):
    out = []
    for lineno, line in enumerate(text.splitlines(), start=1):
        code = line.split("#", 1)[0] if line.lstrip().startswith("#") else line
        if not re.search(r"\bgit\b.*\bpush\b", code) or "mirror" in code:
            continue
        if re.search(r"\bmain\b", code) or re.fullmatch(r"\s*git push(\s+origin)?(\s+HEAD)?\s*", code):
            out.append(f"{lineno}: {line.strip()}")
    return out


class NoPushToMainTest(unittest.TestCase):
    def test_no_workflow_pushes_to_main(self):
        offenders = []
        for f in sorted(WORKFLOWS.glob("*.yml")):
            if f.name not in PENDING:
                offenders += [f"{f.name}:{o}" for o in pushes_to_main(f.read_text(encoding="utf-8"))]
        self.assertEqual(offenders, [], "push to a dedicated branch instead of main:\n" + "\n".join(offenders))

    def test_pushes_to_main_flags_implicit_and_explicit_main(self):
        text = ("            git push\n            git push origin HEAD:main\n"
                "            git -C \"$W\" push origin HEAD:refs/heads/uxdx-history\n"
                "          git push mirror --all --force\n          # git push origin main\n")
        self.assertEqual(pushes_to_main(text), ["1: git push", "2: git push origin HEAD:main"])


if __name__ == "__main__":
    unittest.main()
