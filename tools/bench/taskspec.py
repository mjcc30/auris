"""Task suite loading and validation (one directory per task, see README.md)."""

import json
import re
from pathlib import Path

SHA = re.compile(r"^[0-9a-f]{40}$")
ROLES = ("code", "review")
COMMON = ("id", "role", "title", "base_commit", "source_pr", "why_chosen", "prompt", "success_criteria")


class TaskError(ValueError):
    """A task.json that does not follow the schema."""


def _need(cond, task_id, msg):
    if not cond:
        raise TaskError(f"{task_id}: {msg}")


def _check_code(t):
    v = t.get("verification")
    _need(isinstance(v, dict), t["id"], "missing verification")
    cmds = v.get("test_commands")
    _need(isinstance(cmds, list) and cmds and all(isinstance(c, list) and c for c in cmds), t["id"], "test_commands must be a non-empty list of argv lists")
    _need(isinstance(v.get("clippy_packages"), list) and v["clippy_packages"], t["id"], "clippy_packages must be a non-empty list")
    h = v.get("hidden_tests") or {}
    _need(SHA.match(h.get("solution_commit", "")), t["id"], "hidden_tests.solution_commit must be a full sha")
    _need(isinstance(h.get("files"), list) and h["files"], t["id"], "hidden_tests.files must be a non-empty list")


def _check_review(t, directory):
    r = t.get("review")
    _need(isinstance(r, dict), t["id"], "missing review block")
    _need(isinstance(r.get("clean"), bool), t["id"], "review.clean must be a boolean")
    issues = r.get("expected_issues")
    _need(isinstance(issues, list), t["id"], "review.expected_issues must be a list")
    _need(bool(issues) != r["clean"], t["id"], "a clean review has no expected issue, any other has at least one")
    for i in issues:
        _need(all(i.get(k) for k in ("id", "files", "keywords", "description")), t["id"], f"incomplete expected issue {i}")
    _need((directory / str(r.get("patch_file", ""))).is_file(), t["id"], "review.patch_file not found")


def load_task(directory):
    """Parse and validate `<directory>/task.json`; raises TaskError."""
    directory = Path(directory)
    try:
        t = json.loads((directory / "task.json").read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as e:
        raise TaskError(f"{directory.name}: {e}") from e
    for k in COMMON:
        _need(t.get(k), directory.name, f"missing field {k}")
    _need(t["id"] == directory.name, directory.name, "id must equal the directory name")
    _need(t["role"] in ROLES, t["id"], f"role must be one of {ROLES}")
    _need(SHA.match(t["base_commit"]), t["id"], "base_commit must be a full sha")
    _need(isinstance(t["success_criteria"], list), t["id"], "success_criteria must be a list")
    _check_code(t) if t["role"] == "code" else _check_review(t, directory)
    t["_dir"] = str(directory)
    return t


def load_all(root):
    return [load_task(d) for d in sorted(Path(root).iterdir()) if (d / "task.json").exists()]
