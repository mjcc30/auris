#!/usr/bin/env python
"""Run the agent benchmark: (task x model x attempts) trials, one JSON line each.

  python tools/bench/run.py --dry-run                       validate everything, launch nothing
  python tools/bench/run.py --confirm-spend --attempts 3 --models claude/sonnet --tasks code-fold-695

Each trial exports the task's base commit to a history-free snapshot, runs the
agent on it through `timon`, applies the hidden tests and appends a line to
results/<date>/results.jsonl. Builds go to D:\\projects\\auris\\target-bench-*,
never to C:, and the snapshot and build folder are deleted after every trial.
"""

import argparse
import json
import os
import queue
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import agent  # noqa: E402
import gitops  # noqa: E402
import pricing  # noqa: E402
import taskspec as tasks_mod  # noqa: E402
import verify  # noqa: E402

REPO = HERE.parent.parent
BENCH_ROOT = Path(os.environ.get("AURIS_BENCH_ROOT", "D:/projects/auris"))
MAX_PARALLEL = 2

CODE_FOOTER = """
Rules of this benchmark:
- Work only in the current directory, a git repository without any remote. Never push, never open a pull request.
- Write the failing test first, then the code. Run cargo only for the crates you touch.
- Cargo is already configured with a build directory outside the checkout: do not change it.
- When finished, reply with a short summary of what you changed."""

REVIEW_FOOTER = """
Rules of this benchmark:
- The change to review is the last commit: `git show HEAD`. Read the surrounding code as needed. Do not modify any file.
- Reply with ONLY a JSON array, one object per problem found:
  {"file": "<path>", "line": <number>, "severity": "blocker|major|minor|nit", "title": "<short>", "explanation": "<why it is wrong>"}
- Report real problems only. An empty array `[]` means you found nothing blocking."""


def effective_parallel(n):
    return max(1, min(MAX_PARALLEL, n))


def check_root(root):
    if Path(root).drive.upper() == "C:":
        raise SystemExit("refusing to build on C: (disk almost full): set AURIS_BENCH_ROOT to a D: folder")


def target_dir(run_id, trial_id):
    return BENCH_ROOT / f"target-bench-{run_id}-{trial_id}"


def build_plan(task_list, models, attempts):
    plan = []
    for t in task_list:
        for m in models:
            if t["role"] not in m.get("roles", tasks_mod.ROLES):
                continue
            for a in range(1, attempts + 1):
                plan.append({"trial_id": f"{len(plan) + 1:03d}", "task": t, "backend": m["backend"], "model": m["model"], "attempt": a})
    return plan


def build_prompt(task):
    footer = CODE_FOOTER if task["role"] == "code" else REVIEW_FOOTER
    return task["prompt"].strip() + "\n" + footer


def _env(tdir):
    return {"CARGO_TARGET_DIR": str(tdir)}


def verify_code(task, wt, tdir):
    """build_ok, clippy_ok, hidden_ok: the agent's tree first, then the hidden tests copied over it."""
    v, env = task["verification"], _env(tdir)
    pkgs = [x for p in v["clippy_packages"] for x in ("-p", p)]
    build_ok, _ = verify.run_cmd(["cargo", "check", *pkgs, "--all-targets"], wt, env, 1800)
    clippy_ok = build_ok and verify.clippy(v["clippy_packages"], wt, env)[0]
    h = v["hidden_tests"]
    for f in h["files"]:
        dest = Path(wt) / f
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(gitops.show_file(REPO, h["solution_commit"], f))
    hidden_ok = all(verify.run_cmd(c, wt, env, 1800)[0] for c in v["test_commands"])
    return {"build_ok": build_ok, "clippy_ok": clippy_ok, "hidden_ok": hidden_ok}


def run_trial(item, run_id, slot, results_dir, timeout):
    task, tid = item["task"], item["trial_id"]
    wt, tdir = BENCH_ROOT / f"wt-bench-{run_id}-{tid}", target_dir(run_id, tid)
    row = {
        "run_id": run_id, "trial_id": tid, "task_id": task["id"], "role": task["role"],
        "backend": item["backend"], "model": item["model"], "attempt": item["attempt"],
        "started_at": datetime.now().isoformat(timespec="seconds"),
        "success": False, "error": None, "mission_id": None,
    }
    t0 = time.time()
    try:
        base = gitops.snapshot(REPO, task["base_commit"], wt, tdir)
        if task["role"] == "review":
            gitops.apply_patch(wt, Path(task["_dir"]) / task["review"]["patch_file"])
        name = agent.agent_name(item["backend"], item["model"], slot)
        agent.ensure_agent(name, item["backend"], item["model"], "coder" if task["role"] == "code" else "reviewer", wt)
        row["mission_id"] = agent.spawn(name, build_prompt(task), f"bench {task['id']} {item['model']}")
        finished, text = agent.wait(row["mission_id"], timeout)
        if not finished:
            row["error"] = "timeout or agent failure"
        # a finished turn leaves the mission "running" and vibe-acp holding the folder: end it first
        agent.kill(row["mission_id"])
        if not wait_released(wt):
            print(f"warning: processes still hold {wt}", flush=True)
        st = agent.status(row["mission_id"])
        usage = agent.extract_usage(st)
        row.update({k: usage[k] for k in ("input_tokens", "output_tokens", "cache_read_tokens")})
        row["retries"], row["blocks"] = usage["retries"] or 0, usage["blocks"] or 0
        row["cost_usd"] = pricing.cost_usd(PRICES, item["backend"], item["model"], row)
        if task["role"] == "code":
            (results_dir / "diffs").mkdir(exist_ok=True)
            (results_dir / "diffs" / f"{run_id}-{tid}.patch").write_text(gitops.diff_since(wt, base), encoding="utf-8")
            if not row["error"]:
                row.update(verify_code(task, wt, tdir))
                row["success"] = bool(row["hidden_ok"] and row["clippy_ok"])
        else:
            expected = task["review"]["expected_issues"]
            matched, fp = verify.match_findings(expected, verify.parse_findings(text))
            row.update({"expected": [i["id"] for i in expected], "matched": matched, "false_positives": fp})
            row["success"] = not row["error"] and len(matched) == len(expected) and fp == 0
    except Exception as e:  # one bad trial must not stop the run
        row["error"] = f"{type(e).__name__}: {e}"
    finally:
        row["duration_s"] = round(time.time() - t0, 1)
    row["cost_usd"] = pricing.cost_usd(PRICES, item["backend"], item["model"], row)
    return row


PRICES = {}


def wait_released(path, timeout=30, sleep=time.sleep):
    """Poll until `path` can be renamed (no process holds it); False after `timeout` seconds."""
    probe = Path(str(path) + ".probe")
    for _ in range(max(1, int(timeout))):
        try:
            os.rename(path, probe)
            os.rename(probe, path)
            return True
        except FileNotFoundError:
            return True
        except OSError:
            sleep(1)
    return False


def cleanup(wt, tdir):
    """Delete the worktree, then its build folder only once the worktree is free. Returns what is left."""
    if not gitops.rmtree(wt):
        return [str(wt), str(tdir)]
    return [] if gitops.rmtree(tdir) else [str(tdir)]


def limit_plan(plan, max_trials):
    return plan if not max_trials else plan[:max_trials]


def run_all(plan, run_id, results_dir, parallel, timeout, budget_usd=None):
    """Run the plan. Returns (trials with an error, folders left behind)."""
    slots = queue.Queue()
    for s in range(parallel):
        slots.put(s)
    lock = threading.Lock()
    out = results_dir / "results.jsonl"
    state = {"spent": 0.0, "errors": 0, "left": [], "skipped": 0}

    def work(item):
        try:
            with lock:
                if budget_usd is not None and state["spent"] >= budget_usd:
                    state["skipped"] += 1
                    return
            slot = slots.get()
            try:
                row = run_trial(item, run_id, slot, results_dir, timeout)
            except BaseException as e:  # never let one trial kill the others
                row = {"run_id": run_id, "trial_id": item["trial_id"], "task_id": item["task"]["id"],
                       "model": item["model"], "success": False, "error": f"{type(e).__name__}: {e}"}
            finally:
                slots.put(slot)
            # the result line goes to disk before any cleanup can fail
            with lock:
                with open(out, "a", encoding="utf-8") as f:
                    f.write(json.dumps(row) + "\n")
                state["spent"] += row.get("cost_usd") or 0  # unknown cost counts 0: --budget-usd is an estimate
                state["errors"] += 1 if row.get("error") else 0
            print(f"[{row['trial_id']}] {row['task_id']} {row['model']}: success={row['success']} error={row['error']}", flush=True)
            left = cleanup(BENCH_ROOT / f"wt-bench-{run_id}-{item['trial_id']}", target_dir(run_id, item["trial_id"]))
            with lock:
                state["left"] += left
        except BaseException as e:
            print(f"[{item['trial_id']}] runner error: {type(e).__name__}: {e}", flush=True)
            with lock:
                state["errors"] += 1

    with ThreadPoolExecutor(parallel) as ex:
        list(ex.map(work, plan))
    if state["skipped"]:
        print(f"budget ${budget_usd} reached (estimated ${state['spent']:.2f}): {state['skipped']} trials not started")
    if state["left"]:
        print("folders left behind (still locked, delete them by hand):")
        for p in state["left"]:
            print("  ", p)
    return state["errors"], state["left"]


def dry_run(task_list, models, plan, parallel, run_id):
    """Every check a real run depends on, except the agent. Returns a list of problems."""
    problems = []
    for t in task_list:
        if not gitops.commit_exists(REPO, t["base_commit"]):
            problems.append(f"{t['id']}: base commit {t['base_commit'][:8]} not in the repository (shallow clone?)")
            continue
        if t["role"] == "code":
            h = t["verification"]["hidden_tests"]
            if not gitops.commit_exists(REPO, h["solution_commit"]):
                problems.append(f"{t['id']}: solution commit not found")
                continue
            for f in h["files"]:
                try:
                    gitops.show_file(REPO, h["solution_commit"], f)
                except RuntimeError:
                    problems.append(f"{t['id']}: hidden test {f} missing at the solution commit")
            for word in [Path(f).name for f in h["files"]]:
                if word in t["prompt"]:
                    problems.append(f"{t['id']}: the prompt names the hidden test {word}")
        else:
            patch = Path(t["_dir"]) / t["review"]["patch_file"]
            if not gitops.patch_applies(REPO, t["base_commit"], patch):
                problems.append(f"{t['id']}: review patch does not apply on the base commit")
    for m in models:
        if f"{m['backend']}/{m['model']}" not in PRICES:
            problems.append(f"{m['backend']}/{m['model']}: no entry in prices.json")
    print(f"dry-run: {len(task_list)} tasks, {len(models)} models, {len(plan)} trials, {parallel} in parallel")
    for item in plan[:5]:
        print(f"  {item['trial_id']} {item['task']['id']} {item['backend']}/{item['model']} #{item['attempt']} -> {target_dir(run_id, item['trial_id'])}")
    if len(plan) > 5:
        print(f"  ... {len(plan) - 5} more")
    print(f"timon on PATH: {'yes' if agent.shutil.which('timon') else 'NO (a real run needs it)'}")
    return problems


def select(items, wanted, key):
    if not wanted:
        return items
    keep = [i for i in items if key(i) in wanted]
    missing = set(wanted) - {key(i) for i in keep}
    if missing:
        raise SystemExit(f"unknown selection: {sorted(missing)}")
    return keep


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--tasks", nargs="*", help="task ids (default: all)")
    ap.add_argument("--models", nargs="*", help="backend/model pairs (default: all of models.json)")
    ap.add_argument("--attempts", type=int, default=3)
    ap.add_argument("--parallel", type=int, default=2, help=f"max {MAX_PARALLEL}")
    ap.add_argument("--timeout", type=int, default=1800, help="seconds per agent turn")
    ap.add_argument("--results-root", default=str(HERE / "results"))
    ap.add_argument("--max-trials", type=int, help="run at most N trials of the plan")
    ap.add_argument("--budget-usd", type=float, help="stop starting trials once the estimated cost exceeds this")
    ap.add_argument("--dry-run", action="store_true", help="validate tasks, commits, patches and prices; launch no agent")
    ap.add_argument("--confirm-spend", action="store_true", help="required for a real run: it consumes credits or quota")
    args = ap.parse_args(argv)

    global PRICES
    PRICES = pricing.load_prices(HERE / "prices.json")
    task_list = select(tasks_mod.load_all(HERE / "tasks"), args.tasks, lambda t: t["id"])
    models = json.loads((HERE / "models.json").read_text(encoding="utf-8"))["candidates"]
    models = select(models, args.models, lambda m: f"{m['backend']}/{m['model']}")
    parallel = effective_parallel(args.parallel)
    run_id = datetime.now().strftime("%Y%m%d-%H%M%S")
    plan = limit_plan(build_plan(task_list, models, args.attempts), args.max_trials)

    if args.dry_run:
        problems = dry_run(task_list, models, plan, parallel, run_id)
        for p in problems:
            print("PROBLEM:", p)
        print("dry-run: " + ("FAILED" if problems else "OK"))
        return 1 if problems else 0

    if not args.confirm_spend:
        raise SystemExit("a real run spends credits or quota: add --confirm-spend (or --dry-run)")
    check_root(BENCH_ROOT)
    if not agent.shutil.which("timon"):
        raise SystemExit("timon not found on PATH")
    results_dir = Path(args.results_root) / datetime.now().strftime("%Y-%m-%d")
    results_dir.mkdir(parents=True, exist_ok=True)
    errors, _left = run_all(plan, run_id, results_dir, parallel, args.timeout, args.budget_usd)
    print(f"results: {results_dir / 'results.jsonl'} (score it with tools/bench/score.py)")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
