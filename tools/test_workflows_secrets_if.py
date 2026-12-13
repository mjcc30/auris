#!/usr/bin/env python3
"""No `secrets.` context in `if:` expressions of GitHub workflows (#163).

GitHub's expression parser REJECTS the `secrets` context inside `if:`
(job or step level): a workflow containing `if: ${{ secrets.X != '' }}`
fails to parse, and every run of that workflow dies with conclusion
`failure` and ZERO jobs (observed on mirror.yml line 32 and release.yml
line 415 — dispatch returns 422 "Unrecognized named-value: 'secrets'").

`secrets` IS allowed in `env:` / `with:` values; the guard must then be a
runtime check inside the `run:` script (`if [ -z "$TOKEN" ]; then ...`).

This test scans every .github/workflows/*.yml and fails on any `if:` line
referencing `secrets.`. Stdlib only (CI `tools-tests` job runs bare
`python3 -m unittest`).

Run: python3 -m unittest discover -s tools -p 'test_*.py' -v
"""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOWS = ROOT / ".github" / "workflows"

# `if:` key whose expression mentions the secrets context (forbidden there)
_IF_SECRETS = re.compile(r"^\s*if:\s*.*\bsecrets\.", re.IGNORECASE)


class WorkflowsSecretsIfTest(unittest.TestCase):
    def test_no_secrets_context_in_any_if(self):
        offenders = []
        files = sorted(WORKFLOWS.glob("*.yml")) + sorted(WORKFLOWS.glob("*.yaml"))
        self.assertTrue(files, "no workflow files found")
        for f in files:
            for lineno, line in enumerate(
                f.read_text(encoding="utf-8").splitlines(), start=1
            ):
                if _IF_SECRETS.match(line):
                    offenders.append(f"{f.name}:{lineno}: {line.strip()}")
        self.assertEqual(
            offenders,
            [],
            "`secrets` context is forbidden in `if:` (workflow fails to parse, "
            "runs die with 0 jobs) — move the token to `env:` and guard in the "
            "run script instead:\n" + "\n".join(offenders),
        )


if __name__ == "__main__":
    unittest.main()
