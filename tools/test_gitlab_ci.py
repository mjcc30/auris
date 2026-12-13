#!/usr/bin/env python3
"""Tests for .gitlab-ci.yml schedule semantics (#163).

The GitLab mirror sync (`sync-from-github`) must run on every scheduled
pipeline BY DEFAULT, even if the schedule lost its `SYNC=1` variable (that
loss is what made the mirror go stale while burning the shared-runners
quota with full CI jobs). `SYNC=0` explicitly disables the sync.

Stdlib only (the CI `tools-tests` job runs bare `python3 -m unittest`).

Run: python3 -m unittest discover -s tools -p 'test_*.py' -v
"""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GITLAB_CI = ROOT / ".gitlab-ci.yml"

_TOP = re.compile(r"^([A-Za-z0-9_.-]+):(?:\s*&[A-Za-z0-9_-]+)?\s*$")
_IF = re.compile(r"^\s+-\s+if:\s*'(.*)'\s*$")
_MERGE = re.compile(r"^\s*<<:\s*\*([A-Za-z0-9_-]+)\s*$")


def load_rules(path: Path):
    """Parse the subset of YAML used by .gitlab-ci.yml (stdlib only):
    top-level keys, their `rules:` blocks of `- if: '...'`, YAML anchors
    (`.rules-*` keys) and merge keys (`<<: *anchor`). Returns
    {job_name: [if_expr, ...]} (workflow/anchors/variables excluded)."""
    anchors = {}
    jobs = {}
    key = None
    in_rules = False
    cur_ifs = []
    merges = []

    def flush():
        nonlocal cur_ifs, merges
        if key is not None and (cur_ifs or merges):
            ifs = list(cur_ifs)
            for m in merges:
                ifs.extend(anchors.get(m, []))
            if key.startswith("."):
                anchors[key[1:]] = ifs
            elif key not in ("workflow", "stages", "variables"):
                jobs[key] = ifs
        cur_ifs = []
        merges = []

    for line in path.read_text(encoding="utf-8").splitlines():
        m = _TOP.match(line)
        if m:
            flush()
            key = m.group(1)
            in_rules = False
            continue
        if key is None:
            continue
        if re.match(r"^  rules:\s*$", line):
            in_rules = True
            continue
        if in_rules:
            mi = _IF.match(line)
            if mi:
                cur_ifs.append(mi.group(1))
                continue
        mm = _MERGE.match(line)
        if mm:
            merges.append(mm.group(1))
    flush()
    return jobs


_TERM = re.compile(r'^\s*\$([A-Z_]+)\s*(==|!=)\s*"([^"]*)"\s*$')


def eval_if(expr: str, variables: dict) -> bool:
    """Evaluate the subset of GitLab `if:` expressions used in this file:
    `$VAR == "lit"` / `$VAR != "lit"` joined by `&&` (undefined var = '')."""
    for term in expr.split("&&"):
        m = _TERM.match(term)
        if not m:
            raise AssertionError(f"unsupported rule term: {term!r}")
        var, op, lit = m.groups()
        val = variables.get(var, "")
        ok = (val == lit) if op == "==" else (val != lit)
        if not ok:
            return False
    return True


def matching_jobs(rules: dict, variables: dict) -> set:
    """Job names whose first rule with an `if` evaluates true.
    `changes:` clauses are treated as matching (worst case for quota)."""
    out = set()
    for name, ifs in rules.items():
        for expr in ifs:
            if eval_if(expr, variables):
                out.add(name)
                break
    return out


class GitlabCiScheduleTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rules = load_rules(GITLAB_CI)

    def test_file_parses_and_has_sync_job(self):
        self.assertIn("sync-from-github", self.rules)
        for expected in ("rustfmt", "clippy", "rust-tests", "ui", "docs"):
            self.assertIn(expected, self.rules)

    def test_schedule_defaults_to_sync_only(self):
        # Schedule WITHOUT any SYNC variable: only the mirror sync runs,
        # the CI jobs must NOT burn the shared-runners quota (#163).
        jobs = matching_jobs(self.rules, {
            "CI_PIPELINE_SOURCE": "schedule",
            "CI_COMMIT_BRANCH": "main",
        })
        self.assertEqual(jobs, {"sync-from-github"})

    def test_schedule_sync_zero_disables_everything(self):
        jobs = matching_jobs(self.rules, {
            "CI_PIPELINE_SOURCE": "schedule",
            "CI_COMMIT_BRANCH": "main",
            "SYNC": "0",
        })
        self.assertEqual(jobs, set())

    def test_schedule_sync_one_keeps_working(self):
        jobs = matching_jobs(self.rules, {
            "CI_PIPELINE_SOURCE": "schedule",
            "CI_COMMIT_BRANCH": "main",
            "SYNC": "1",
        })
        self.assertEqual(jobs, {"sync-from-github"})

    def test_push_main_runs_ci_not_sync(self):
        jobs = matching_jobs(self.rules, {
            "CI_PIPELINE_SOURCE": "push",
            "CI_COMMIT_BRANCH": "main",
        })
        self.assertNotIn("sync-from-github", jobs)
        for expected in ("rustfmt", "clippy", "rust-tests", "ui", "docs"):
            self.assertIn(expected, jobs)

    def test_merge_request_runs_ci_not_sync(self):
        jobs = matching_jobs(self.rules, {
            "CI_PIPELINE_SOURCE": "merge_request_event",
            "CI_COMMIT_BRANCH": "feat/x",
        })
        self.assertNotIn("sync-from-github", jobs)
        for expected in ("rustfmt", "clippy", "rust-tests", "ui", "docs"):
            self.assertIn(expected, jobs)


if __name__ == "__main__":
    unittest.main()
