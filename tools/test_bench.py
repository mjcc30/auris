#!/usr/bin/env python3
"""Tests for tools/bench (agent benchmark): task parsing, scoring, dry-run.

Run: python -m unittest discover -s tools -p 'test_*.py' -v
"""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BENCH = ROOT / "tools" / "bench"
sys.path.insert(0, str(BENCH))

import agent  # noqa: E402
import pricing  # noqa: E402
import run  # noqa: E402
import score  # noqa: E402
import taskspec as tasks  # noqa: E402
import verify  # noqa: E402


def have_commit(sha):
    r = subprocess.run(["git", "cat-file", "-e", sha + "^{commit}"], cwd=ROOT, capture_output=True)
    return r.returncode == 0


def code_task(**over):
    t = {
        "id": "code-x",
        "role": "code",
        "title": "x",
        "base_commit": "a" * 40,
        "source_pr": "#1",
        "why_chosen": "small",
        "prompt": "do it",
        "success_criteria": ["tests pass"],
        "verification": {
            "test_commands": [["cargo", "test", "-p", "x"]],
            "clippy_packages": ["x"],
            "hidden_tests": {"solution_commit": "b" * 40, "files": ["crates/x/tests/t.rs"]},
        },
    }
    t.update(over)
    return t


class TaskParsingTest(unittest.TestCase):
    def write(self, tmp, task):
        d = Path(tmp) / task["id"]
        d.mkdir()
        (d / "task.json").write_text(json.dumps(task), encoding="utf-8")
        return d

    def test_valid_code_task(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = self.write(tmp, code_task())
            self.assertEqual(tasks.load_task(d)["id"], "code-x")

    def test_id_must_match_directory(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = self.write(tmp, code_task())
            d = d.rename(d.parent / "other")
            with self.assertRaises(tasks.TaskError):
                tasks.load_task(d)

    def test_missing_field_is_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = code_task()
            del t["why_chosen"]
            with self.assertRaises(tasks.TaskError):
                tasks.load_task(self.write(tmp, t))

    def test_bad_base_commit_is_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(tasks.TaskError):
                tasks.load_task(self.write(tmp, code_task(base_commit="main")))

    def test_code_task_needs_hidden_tests(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = code_task()
            t["verification"]["hidden_tests"]["files"] = []
            with self.assertRaises(tasks.TaskError):
                tasks.load_task(self.write(tmp, t))

    def test_review_task_needs_expected_issues_unless_clean(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = code_task(id="review-x", role="review")
            t["review"] = {"patch_file": "review.patch", "clean": False, "expected_issues": []}
            del t["verification"]
            d = self.write(tmp, t)
            (d / "review.patch").write_text("x", encoding="utf-8")
            with self.assertRaises(tasks.TaskError):
                tasks.load_task(d)
            t["review"]["clean"] = True
            (d / "task.json").write_text(json.dumps(t), encoding="utf-8")
            self.assertEqual(tasks.load_task(d)["role"], "review")

    def test_review_patch_file_must_exist(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = code_task(id="review-x", role="review")
            del t["verification"]
            t["review"] = {"patch_file": "nope.patch", "clean": True, "expected_issues": []}
            with self.assertRaises(tasks.TaskError):
                tasks.load_task(self.write(tmp, t))

    def test_shipped_tasks_are_valid_and_balanced(self):
        loaded = tasks.load_all(BENCH / "tasks")
        roles = sorted(t["role"] for t in loaded)
        self.assertEqual(roles, ["code"] * 4 + ["review"] * 2)
        self.assertTrue(any(t["review"]["clean"] for t in loaded if t["role"] == "review"))
        injected = [t for t in loaded if t["role"] == "review" and not t["review"]["clean"]]
        self.assertTrue(all(len(t["review"]["expected_issues"]) >= 2 for t in injected))

    def test_prompts_never_leak_the_hidden_tests(self):
        for t in tasks.load_all(BENCH / "tasks"):
            if t["role"] != "code":
                continue
            for f in t["verification"]["hidden_tests"]["files"]:
                self.assertNotIn(Path(f).name, t["prompt"], t["id"])
            self.assertNotIn(t["verification"]["hidden_tests"]["solution_commit"], t["prompt"])


class FindingsTest(unittest.TestCase):
    expected = [
        {"id": "e1", "files": ["auth.rs"], "keywords": ["starts_with", "prefix"], "description": "d"},
        {"id": "e2", "files": ["auth.rs"], "keywords": ["null"], "description": "d"},
    ]

    def test_parse_findings_takes_the_last_json_array(self):
        text = 'thinking [1]\n```json\n[{"file": "a.rs", "title": "t"}]\n```\n'
        self.assertEqual(verify.parse_findings(text), [{"file": "a.rs", "title": "t"}])

    def test_parse_findings_garbage_is_empty(self):
        self.assertEqual(verify.parse_findings("no json here"), [])

    def test_match_counts_hits_and_false_positives(self):
        findings = [
            {"file": "crates/auris-web/src/auth.rs", "severity": "major", "title": "Prefix match", "explanation": "starts_with accepts evil"},
            {"file": "crates/auris-web/src/other.rs", "severity": "major", "title": "Bogus", "explanation": "x"},
            {"file": "crates/auris-web/src/other.rs", "severity": "nit", "title": "Style", "explanation": "x"},
        ]
        matched, fp = verify.match_findings(self.expected, findings)
        self.assertEqual(matched, ["e1"])
        self.assertEqual(fp, 1)  # nits are never false positives

    def test_one_finding_matches_at_most_one_issue(self):
        findings = [{"file": "auth.rs", "severity": "major", "title": "null prefix", "explanation": ""}]
        matched, _ = verify.match_findings(self.expected, findings)
        self.assertEqual(len(matched), 1)


class PricingTest(unittest.TestCase):
    prices = {
        "m/flash": {"billing": "token", "input_per_m": 0.21, "output_per_m": 0.60, "cache_read_per_m": 0.025},
        "m/unknown": {"billing": "token", "input_per_m": None, "output_per_m": None, "cache_read_per_m": None},
        "c/sonnet": {"billing": "subscription", "input_per_m": None, "output_per_m": None, "cache_read_per_m": None},
    }

    def test_token_cost(self):
        usage = {"input_tokens": 1_000_000, "output_tokens": 500_000, "cache_read_tokens": 2_000_000}
        self.assertAlmostEqual(pricing.cost_usd(self.prices, "m", "flash", usage), 0.21 + 0.30 + 0.05)

    def test_unknown_price_or_usage_is_none_never_zero(self):
        self.assertIsNone(pricing.cost_usd(self.prices, "m", "unknown", {"input_tokens": 1, "output_tokens": 1}))
        self.assertIsNone(pricing.cost_usd(self.prices, "c", "sonnet", {"input_tokens": 1, "output_tokens": 1}))
        self.assertIsNone(pricing.cost_usd(self.prices, "zz", "none", {"input_tokens": 1, "output_tokens": 1}))
        self.assertIsNone(pricing.cost_usd(self.prices, "m", "flash", {"input_tokens": None, "output_tokens": None}))

    def test_shipped_prices_follow_the_brief(self):
        p = pricing.load_prices(BENCH / "prices.json")
        mistral = "https://docs.mistral.ai/inference/pricing"
        for key, (inp, out, cache) in {
            "acp-mistral-vibe/mistral-5-0-nano": (0.105, 0.30, 0.0125),
            "acp-mistral-vibe/mistral-5-0-flash": (0.21, 0.60, 0.025),
            "acp-mistral-vibe/mistral-large-4": (0.70, 2.10, 0.07),
            "acp-mistral-vibe/zai-glm-5-3": (1.40, 4.40, 0.14),
            "acp-mistral-vibe/zai-glm-5-3-flash": (0.15, 0.50, 0.03),
            "acp-mistral-vibe/deepseek-v4-1-flash-1017": (0.30, 1.20, 0.007),
        }.items():
            e = p[key]
            self.assertEqual((e["input_per_m"], e["output_per_m"], e["cache_read_per_m"]), (inp, out, cache), key)
            self.assertEqual(e["billing"], "token", key)
            self.assertEqual(e["source"], mistral, key)
            self.assertEqual(e["checked"], "2026-12-19", key)
        self.assertNotIn("acp-mistral-vibe/mistral-large-4-0", p)  # no duplicate price entry
        claude = "https://platform.claude.com/docs/en/about-claude/pricing"
        for key, (inp, out, cache) in {
            "claude/opus": (4.00, 20.00, 0.20),
            "claude/sonnet": (2.00, 10.00, 0.10),
            "claude/haiku": (0.10, 0.50, 0.01),
        }.items():
            e = p[key]
            self.assertEqual((e["input_per_m"], e["output_per_m"], e["cache_read_per_m"]), (inp, out, cache), key)
            self.assertEqual(e["billing"], "subscription", key)
            self.assertEqual(e["source"], claude, key)
            self.assertEqual(e["checked"], "2026-12-19", key)
            self.assertIn("equivalent", e["estimate"], key)
        self.assertIn("100000", p["claude/haiku"]["estimate"])  # long-context tier noted
        codex = p["codex/gpt-5.6-luna"]
        self.assertEqual((codex["input_per_m"], codex["output_per_m"], codex["cache_read_per_m"]), (0.20, 1.20, 0.02))
        self.assertEqual(codex["billing"], "subscription")
        self.assertEqual(codex["checked"], "2026-12-19")
        self.assertIn("equivalent", codex["estimate"])

    def test_every_candidate_has_a_price_entry(self):
        models = json.loads((BENCH / "models.json").read_text(encoding="utf-8"))
        p = pricing.load_prices(BENCH / "prices.json")
        for m in models["candidates"]:
            self.assertIn(f"{m['backend']}/{m['model']}", p)
            self.assertNotEqual(m["backend"], "local")
            self.assertNotEqual(m["model"], "local")

    def test_every_candidate_has_non_null_prices(self):
        models = json.loads((BENCH / "models.json").read_text(encoding="utf-8"))
        p = pricing.load_prices(BENCH / "prices.json")
        excluded = {f"{e['backend']}/{e['model']}" for e in models.get("excluded", [])}
        for m in models["candidates"]:
            key = f"{m['backend']}/{m['model']}"
            self.assertNotIn(key, excluded, key)
            entry = p[key]
            self.assertIsNotNone(entry["input_per_m"], key)
            self.assertIsNotNone(entry["output_per_m"], key)

    def test_excluded_models_are_out_of_candidates_and_prices(self):
        models = json.loads((BENCH / "models.json").read_text(encoding="utf-8"))
        p = pricing.load_prices(BENCH / "prices.json")
        candidates = {f"{m['backend']}/{m['model']}" for m in models["candidates"]}
        self.assertEqual(
            {f"{e['backend']}/{e['model']}" for e in models["excluded"]},
            {"acp-mistral-vibe/mistral-medium-3.5", "acp-mistral-vibe/devstral-small"},
        )
        for e in models["excluded"]:
            key = f"{e['backend']}/{e['model']}"
            self.assertNotIn(key, candidates, key)
            self.assertNotIn(key, p, key)
            self.assertTrue(e["reason"], key)

    def test_large_4_is_one_candidate_with_a_price(self):
        models = json.loads((BENCH / "models.json").read_text(encoding="utf-8"))
        p = pricing.load_prices(BENCH / "prices.json")
        keys = [f"{m['backend']}/{m['model']}" for m in models["candidates"]]
        self.assertEqual(len(keys), len(set(keys)))
        # mistral-large-4-0 is the canonical id of the same Mistral Large 4
        # (Vibe catalog, 2026-12-19): one candidate, one price entry, never two
        large = [k for k in keys if "large-4" in k]
        self.assertEqual(large, ["acp-mistral-vibe/mistral-large-4"])
        self.assertNotIn("acp-mistral-vibe/mistral-large-4-0", keys)
        self.assertNotIn("acp-mistral-vibe/mistral-large-4-0", p)
        entry = p["acp-mistral-vibe/mistral-large-4"]
        self.assertIsNotNone(entry["input_per_m"])
        self.assertIsNotNone(entry["output_per_m"])


class ScoreTest(unittest.TestCase):
    def row(self, **kw):
        base = {
            "task_id": "code-x", "role": "code", "backend": "b", "model": "m", "success": True,
            "hidden_ok": True, "build_ok": True, "clippy_ok": True, "retries": 0, "blocks": 0,
            "input_tokens": 1_000_000, "output_tokens": 0, "cache_read_tokens": 0,
            "duration_s": 60, "cost_usd": 1.0, "error": None,
        }
        base.update(kw)
        return base

    def test_code_quality_formula(self):
        self.assertEqual(score.trial_quality(self.row()), 100)
        self.assertEqual(score.trial_quality(self.row(hidden_ok=False, success=False)), 40)  # builds + clippy + autonomy
        self.assertEqual(score.trial_quality(self.row(hidden_ok=False, build_ok=False, clippy_ok=False)), 10)
        self.assertEqual(score.trial_quality(self.row(retries=1)), 95)
        self.assertEqual(score.trial_quality(self.row(retries=1, blocks=1)), 90)
        self.assertEqual(score.trial_quality(self.row(error="agent crashed")), 0)

    def test_review_quality_formula(self):
        r = self.row(role="review", matched=["a", "b"], expected=["a", "b", "c", "d"], false_positives=0)
        self.assertEqual(score.trial_quality(r), 0.7 * 50 + 30)
        r["false_positives"] = 3
        self.assertEqual(score.trial_quality(r), 35)

    def test_clean_review_quality_is_false_positives_only(self):
        r = self.row(role="review", matched=[], expected=[], false_positives=0)
        self.assertEqual(score.trial_quality(r), 100)
        r["false_positives"] = 1
        self.assertAlmostEqual(score.trial_quality(r), 100 * (1 - 1 / 3))

    def test_aggregate_per_role_and_model(self):
        rows = [self.row(), self.row(success=False, hidden_ok=False, cost_usd=3.0), self.row(model="n", cost_usd=None)]
        agg = score.aggregate(rows)
        by = {(a["role"], a["model"]): a for a in agg}
        self.assertEqual(by[("code", "m")]["trials"], 2)
        self.assertEqual(by[("code", "m")]["success_rate"], 0.5)
        self.assertEqual(by[("code", "m")]["mean_cost_usd"], 2.0)
        self.assertAlmostEqual(by[("code", "m")]["quality_per_usd"], by[("code", "m")]["mean_quality"] / 2.0)
        self.assertIsNone(by[("code", "n")]["mean_cost_usd"])
        self.assertIsNone(by[("code", "n")]["quality_per_usd"])

    def test_markdown_and_json_outputs(self):
        agg = score.aggregate([self.row()])
        md = score.to_markdown(agg)
        self.assertIn("| code |", md)
        self.assertIn("quality/$", md)
        json.dumps(agg)

    def test_main_reads_results_and_writes_both_outputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            res = Path(tmp) / "results.jsonl"
            res.write_text(json.dumps(self.row()) + "\n\n", encoding="utf-8")
            code = score.main([str(res), "--out-dir", tmp])
            self.assertEqual(code, 0)
            self.assertTrue((Path(tmp) / "score.md").exists())
            self.assertEqual(json.loads((Path(tmp) / "score.json").read_text(encoding="utf-8"))[0]["trials"], 1)


class UsageTest(unittest.TestCase):
    def test_extract_usage_walks_nested_status(self):
        status = {"mission": {"usage": {"input_tokens": 10, "output_tokens": 5, "cache_read_input_tokens": 3}}, "retries": 2}
        u = agent.extract_usage(status)
        self.assertEqual((u["input_tokens"], u["output_tokens"], u["cache_read_tokens"]), (10, 5, 3))

    def test_extract_usage_absent_is_none(self):
        u = agent.extract_usage({"status": "done"})
        self.assertIsNone(u["input_tokens"])


class SnapshotTest(unittest.TestCase):
    def test_snapshot_has_no_history_and_diff_ignores_cargo_config(self):
        import gitops

        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "src"
            src.mkdir()
            gitops.git(["init", "-q"], src)
            (src / "a.txt").write_text("one\n", encoding="utf-8")
            gitops.commit_all(src, "first")
            (src / "a.txt").write_text("two\n", encoding="utf-8")
            sha = gitops.commit_all(src, "second")
            wt = Path(tmp) / "wt"
            base = gitops.snapshot(src, sha, wt, Path(tmp) / "target")
            self.assertEqual(gitops.git(["rev-list", "--count", "HEAD"], wt).stdout.strip(), "1")
            self.assertEqual((wt / "a.txt").read_text(encoding="utf-8"), "two\n")
            self.assertIn("target-dir", (wt / ".cargo" / "config.toml").read_text(encoding="utf-8"))
            (wt / "b.txt").write_text("new\n", encoding="utf-8")
            d = gitops.diff_since(wt, base)
            self.assertIn("b.txt", d)
            self.assertNotIn("config.toml", d)
            gitops.rmtree(wt)
            self.assertFalse(wt.exists())


class UsageRealStatusTest(unittest.TestCase):
    def test_extract_usage_reads_tokens_in_out_of_mission_status(self):
        # measured shape: mission_status exposes tokens_in / tokens_out, total_cost_usd is 0 for Vibe
        st = {"mission_id": "m", "turn_complete": True, "liveness": "turn_done",
              "tokens_in": 3376795, "tokens_out": 31365, "total_cost_usd": 0}
        u = agent.extract_usage(st)
        self.assertEqual((u["input_tokens"], u["output_tokens"]), (3376795, 31365))
        self.assertIsNone(u["cache_read_tokens"])


class RmtreeTest(unittest.TestCase):
    def test_locked_directory_is_kept_and_reported_never_raised(self):
        import gitops
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp) / "wt"
            d.mkdir()
            sleeps = []
            with mock.patch.object(gitops.shutil, "rmtree", side_effect=PermissionError(32, "in use")):
                ok = gitops.rmtree(d, attempts=3, delay=0.5, sleep=sleeps.append)
            self.assertFalse(ok)
            self.assertTrue(d.exists())
            self.assertEqual(sleeps, [0.5, 1.0])  # growing delay, none after the last try

    def test_released_after_a_retry(self):
        import gitops
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp) / "wt"
            d.mkdir()
            real = gitops.shutil.rmtree
            calls = {"n": 0}

            def flaky(path, **kw):
                calls["n"] += 1
                if calls["n"] < 2:
                    raise PermissionError(32, "in use")
                return real(path, **kw)

            with mock.patch.object(gitops.shutil, "rmtree", side_effect=flaky):
                self.assertTrue(gitops.rmtree(d, attempts=3, delay=0, sleep=lambda s: None))
            self.assertFalse(d.exists())


class RunnerRobustnessTest(unittest.TestCase):
    """Fakes only: no agent, no build, no spend."""

    def setUp(self):
        from unittest import mock

        self.mock = mock
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        self.events = []
        self.patches = [
            mock.patch.object(run.gitops, "snapshot", lambda *a: self.events.append("snapshot") or "base"),
            mock.patch.object(run.gitops, "diff_since", lambda wt, base: self.events.append("diff") or "DIFF"),
            mock.patch.object(run.agent, "ensure_agent", lambda *a: None),
            mock.patch.object(run.agent, "spawn", lambda *a: "mission-1"),
            mock.patch.object(run.agent, "wait", lambda m, t: (True, "")),
            mock.patch.object(run.agent, "kill", lambda m: self.events.append("kill")),
            mock.patch.object(run.agent, "status", lambda m: {"tokens_in": 1000000, "tokens_out": 1000}),
            mock.patch.object(run, "wait_released", lambda p, **k: self.events.append("released") or True),
            mock.patch.object(run, "verify_code", lambda *a: self.events.append("verify") or
                              {"build_ok": True, "clippy_ok": True, "hidden_ok": True}),
            mock.patch.object(run, "PRICES", {"b/m": {"input_per_m": 1.0, "output_per_m": 2.0}}),
        ]
        for p in self.patches:
            p.start()
        (self.dir / "diffs").mkdir()

    def tearDown(self):
        for p in self.patches:
            p.stop()
        self.tmp.cleanup()

    def item(self, tid="001"):
        return {"trial_id": tid, "task": code_task(), "backend": "b", "model": "m", "attempt": 1}

    def test_mission_killed_before_verify_and_diff_saved(self):
        row = run.run_trial(self.item(), "r", 0, self.dir, 10)
        self.assertLess(self.events.index("kill"), self.events.index("released"))
        self.assertLess(self.events.index("released"), self.events.index("verify"))
        self.assertTrue(row["success"])
        self.assertEqual((row["input_tokens"], row["output_tokens"]), (1000000, 1000))
        self.assertAlmostEqual(row["cost_usd"], 1.002)
        self.assertEqual((self.dir / "diffs" / "r-001.patch").read_text(encoding="utf-8"), "DIFF")

    def test_row_written_before_cleanup_and_locked_dirs_listed(self):
        order = []
        with self.mock.patch.object(run, "run_trial", lambda *a: {"trial_id": "001", "task_id": "t", "model": "m", "success": True, "error": None}), \
                self.mock.patch.object(run, "cleanup", lambda *a: order.append(("cleanup", (self.dir / "results.jsonl").exists())) or ["D:/left"]):
            errors, left = run.run_all([self.item()], "r", self.dir, 1, 10)
        self.assertEqual(order, [("cleanup", True)])
        self.assertEqual((errors, left), (0, ["D:/left"]))

    def test_target_kept_while_worktree_locked(self):
        removed = []
        with self.mock.patch.object(run.gitops, "rmtree", lambda p, **k: removed.append(str(p)) or False):
            left = run.cleanup(self.dir / "wt", self.dir / "tg")
        self.assertEqual(len(removed), 1)
        self.assertEqual(len(left), 2)

    def test_exception_in_a_trial_never_kills_the_run(self):
        calls = []

        def boom(item, *a):
            calls.append(item["trial_id"])
            if item["trial_id"] == "001":
                raise RuntimeError("boom")
            return {"trial_id": item["trial_id"], "task_id": "t", "model": "m", "success": True, "error": None}

        with self.mock.patch.object(run, "run_trial", boom), self.mock.patch.object(run, "cleanup", lambda *a: []):
            errors, _ = run.run_all([self.item("001"), self.item("002")], "r", self.dir, 1, 10)
        self.assertEqual(calls, ["001", "002"])
        self.assertEqual(errors, 1)
        rows = [json.loads(l) for l in (self.dir / "results.jsonl").read_text(encoding="utf-8").splitlines()]
        self.assertIn("boom", rows[0]["error"])
        self.assertTrue(rows[1]["success"])

    def test_budget_stops_before_engaging_a_trial(self):
        def fake(item, *a):
            return {"trial_id": item["trial_id"], "task_id": "t", "model": "m", "success": True, "error": None, "cost_usd": 0.6}

        with self.mock.patch.object(run, "run_trial", fake), self.mock.patch.object(run, "cleanup", lambda *a: []):
            run.run_all([self.item(f"00{i}") for i in range(4)], "r", self.dir, 1, 10, budget_usd=1.0)
        rows = (self.dir / "results.jsonl").read_text(encoding="utf-8").splitlines()
        self.assertEqual(len(rows), 2)  # 0.6, 1.2 > 1.0: the third is not started

    def test_max_trials_and_exit_code(self):
        self.assertEqual(len(run.limit_plan(list(range(10)), 3)), 3)
        self.assertEqual(len(run.limit_plan(list(range(10)), None)), 10)


class DryRunTest(unittest.TestCase):
    def test_plan_expands_tasks_models_and_attempts(self):
        ts = [code_task(id="a"), code_task(id="b")]
        ms = [{"backend": "x", "model": "m1"}, {"backend": "y", "model": "m2"}]
        plan = run.build_plan(ts, ms, attempts=3)
        self.assertEqual(len(plan), 2 * 2 * 3)
        self.assertEqual(len({p["trial_id"] for p in plan}), len(plan))

    def test_parallelism_is_capped_at_two(self):
        self.assertEqual(run.effective_parallel(8), 2)
        self.assertEqual(run.effective_parallel(1), 1)
        self.assertEqual(run.effective_parallel(0), 1)

    def test_build_dir_is_on_d_drive_never_c(self):
        p = str(run.target_dir("r1", "t1")).replace("\\", "/")
        self.assertTrue(p.startswith("D:/projects/auris/target-bench-"), p)

    @unittest.skipUnless(have_commit("0e42fc16"), "history not available (shallow clone)")
    def test_dry_run_validates_shipped_suite_without_agent(self):
        with tempfile.TemporaryDirectory() as tmp:
            rc = run.main(["--dry-run", "--attempts", "1", "--results-root", tmp])
            self.assertEqual(rc, 0)
            # a dry run launches nothing and writes no trial line
            files = list(Path(tmp).rglob("results.jsonl"))
            for f in files:
                self.assertEqual(f.read_text(encoding="utf-8"), "")


if __name__ == "__main__":
    unittest.main()
