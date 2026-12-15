#!/usr/bin/env python3
"""pr-screenshots.yml never runs PR code with a write token (#594).

The workflow checks out a PR head (possibly from a fork) and runs its
`npm ci`, build and scripts. That job must hold no write permission and no
persisted git credential. Commenting and pushing to `pr-screenshots` happen
in a separate job that checks out `main`, so only trusted code sees the
write token.

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`).
"""

import unittest
from pathlib import Path

from test_release_publish_guard import split_workflow

WORKFLOW = Path(__file__).resolve().parent.parent / ".github" / "workflows" / "pr-screenshots.yml"


class PrScreenshotsGuardTest(unittest.TestCase):
    def setUp(self):
        self.head, self.jobs = split_workflow(WORKFLOW.read_text(encoding="utf-8"))

    def test_no_workflow_level_write_permission(self):
        self.assertNotRegex(self.head, r":\s*write")

    def test_job_running_pr_code_is_read_only(self):
        runners = [j for j, t in self.jobs.items() if "gh pr checkout" in t]
        self.assertEqual(len(runners), 1, runners)
        text = self.jobs[runners[0]]
        self.assertNotRegex(text, r":\s*write")
        self.assertIn("persist-credentials: false", text)
        self.assertNotIn("pr-comment.mjs", text)
        self.assertNotIn("git push", text)

    def test_writing_job_runs_main_code_only(self):
        writers = [j for j, t in self.jobs.items() if "pr-comment.mjs" in t or "git push" in t]
        self.assertTrue(writers)
        for job in writers:
            text = self.jobs[job]
            self.assertNotIn("gh pr checkout", text, job)
            self.assertIn("ref: main", text, job)
            self.assertIn("--ignore-scripts", text, job)


if __name__ == "__main__":
    unittest.main()
