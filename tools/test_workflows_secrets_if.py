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


class ReleaseWorkflowTagGuardTest(unittest.TestCase):
    """release.yml jobs must only run on version tags (#163).

    A `workflow_dispatch` on a branch used to run the full release
    (packaging jobs failing off-tag and turning the PR red). Every job
    under `jobs:` must carry `if: startsWith(github.ref, 'refs/tags/v')`.
    """

    def test_every_release_job_guarded_to_tags(self):
        path = WORKFLOWS / "release.yml"
        lines = path.read_text(encoding="utf-8").splitlines()
        in_jobs = False
        current = None
        guarded = {}
        for line in lines:
            if re.match(r"^jobs:\s*$", line):
                in_jobs = True
                continue
            if in_jobs and re.match(r"^[a-zA-Z]", line):
                in_jobs = False
            m = re.match(r"^  ([a-zA-Z][\w-]*):\s*$", line)
            if in_jobs and m:
                current = m.group(1)
                guarded[current] = False
                continue
            if in_jobs and current and re.match(r"^    if:.*refs/tags/", line):
                guarded[current] = True
        self.assertTrue(guarded, "no jobs found in release.yml")
        unguarded = [j for j, ok in guarded.items() if not ok]
        self.assertEqual(
            unguarded,
            [],
            f"release.yml jobs without a refs/tags guard (they would run on "
            f"branch dispatches and fail off-tag): {unguarded}",
        )


if __name__ == "__main__":
    unittest.main()
