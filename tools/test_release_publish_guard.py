#!/usr/bin/env python3
"""Publishing a release needs a human approval (#593).

Auto-update follows the `nightly` channel by default, so whatever
nightly.yml publishes reaches every install at its next check. Two rules:

- no workflow-level `contents: write`: build jobs run `npm ci` and cargo
  build scripts and must not hold a token that can push to main;
- a job that publishes a GitHub release runs in the `release` environment,
  whose required reviewer approves each run, and is the only job granted
  `contents: write`.

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`).
"""

import re
import unittest
from pathlib import Path

WORKFLOWS = Path(__file__).resolve().parent.parent / ".github" / "workflows"
PUBLISHING = ("nightly.yml", "release.yml")


def split_workflow(text):
    """Returns (top-level text before `jobs:`, {job id: job text})."""
    head, _, body = text.partition("\njobs:\n")
    jobs, current = {}, None
    for line in body.splitlines():
        m = re.match(r"^  ([a-zA-Z][\w-]*):\s*$", line)
        if m:
            current = m.group(1)
            jobs[current] = []
        elif re.match(r"^\S", line):
            current = None
        elif current:
            jobs[current].append(line)
    return head, {k: "\n".join(v) for k, v in jobs.items()}


class ReleasePublishGuardTest(unittest.TestCase):
    def test_no_workflow_level_write_permission(self):
        for name in PUBLISHING:
            head, _ = split_workflow((WORKFLOWS / name).read_text(encoding="utf-8"))
            self.assertNotRegex(head, r":\s*write", f"{name}: workflow-level write permission")

    def test_publishing_jobs_need_the_release_environment(self):
        for name in PUBLISHING:
            _, jobs = split_workflow((WORKFLOWS / name).read_text(encoding="utf-8"))
            publishers = [j for j, t in jobs.items() if "action-gh-release" in t]
            self.assertTrue(publishers, f"{name}: no release-publishing job found")
            for job in publishers:
                self.assertRegex(jobs[job], r"\n    environment: release\s*(\n|$)", f"{name}:{job}")
                self.assertRegex(jobs[job], r"contents: write", f"{name}:{job}")
            for job, text in jobs.items():
                if job not in publishers:
                    self.assertNotRegex(text, r":\s*write", f"{name}:{job} must stay read-only")

    def test_a_pull_request_builds_the_packages_and_publishes_nothing(self):
        """#988: release.yml also runs on a pull request, from a fork included."""
        workflow = (WORKFLOWS / "release.yml").read_text(encoding="utf-8")
        head, jobs = split_workflow(workflow)
        # The whole file but the publishing job: a workflow-level `env` reaches every job.
        self.assertNotRegex(workflow.replace(jobs["release"], ""), r"(?i)\bsecrets\b|github\.token|GITHUB_TOKEN")
        # pull_request gives a fork a read-only token and no secret; pull_request_target does not.
        self.assertRegex(head, r"\n  pull_request:\n")
        self.assertNotIn("pull_request_target", head)
        self.assertRegex(head, r"\npermissions:\n  contents: read\n$")

        tag = "startsWith(github.ref, 'refs/tags/v')"
        conditions = {j: re.findall(r"^    if: \$\{\{ (.+) \}\}$", t, flags=re.M) for j, t in jobs.items()}
        self.assertEqual(conditions.pop("release"), [tag])
        self.assertEqual(sorted(conditions), ["build", "deb", "flatpak", "installer-win", "rpm", "ui", "version"])
        for job, found in conditions.items():
            self.assertEqual(found, [f"github.event_name == 'pull_request' || {tag}"], job)
            text = jobs[job]
            self.assertNotRegex(text, r"(?m)^    (permissions|environment):", job)
            self.assertNotRegex(text, r"\bgh (release|api)\b|docker (login|push)|git push|curl ", job)
            # Artifacts of the run are the only thing these actions can write.
            allowed = {"checkout", "setup-node", "download-artifact", "upload-artifact", "rust-toolchain"}
            self.assertLessEqual({u.split("/")[1] for u in re.findall(r"uses: ([^@\s]+)@", text)}, allowed, job)

    def test_a_newer_push_cancels_a_pull_request_run_and_never_a_tag_run(self):
        head, _ = split_workflow((WORKFLOWS / "release.yml").read_text(encoding="utf-8"))
        # The run id is unique: a tag run shares its group with no other run.
        self.assertIn("  group: release-${{ github.event_name == 'pull_request' && github.ref || github.run_id }}\n", head)
        self.assertIn("  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n", head)

    def test_split_workflow_finds_jobs_and_header(self):
        head, jobs = split_workflow(
            "on: push\npermissions:\n  contents: read\n\njobs:\n  a:\n    runs-on: x\n  b:\n    steps: []\n"
        )
        self.assertIn("contents: read", head)
        self.assertEqual(sorted(jobs), ["a", "b"])
        self.assertIn("runs-on: x", jobs["a"])


if __name__ == "__main__":
    unittest.main()
