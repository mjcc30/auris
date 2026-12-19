"""Thin wrapper over the `timon` CLI: one benchmark agent per (model, slot).

`timon spawn` cannot force a backend or a model, so the runner keeps a few
agents named `bench-<backend>-<model>-s<slot>` (created on first use) and
points their `cwd` at the trial's snapshot before each spawn.
"""

import json
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

# no push, no PR, no GitHub: the snapshot has no remote anyway
DISALLOWED = "Bash(git push:*),Bash(gh:*),Bash(timon:*)"
ALLOWED = "Bash,Read,Edit,Write,Glob,Grep"
SYSTEM_PROMPT = "You are a benchmark agent. Do exactly the task you are given, in the current directory only."

_KEYS = {
    "input_tokens": ("tokens_in", "input_tokens", "prompt_tokens", "inputtokens"),
    "output_tokens": ("tokens_out", "output_tokens", "completion_tokens", "outputtokens"),
    "cache_read_tokens": ("cache_read_input_tokens", "cache_read_tokens", "cached_tokens", "tokens_cache_read"),
    "retries": ("retries", "retry_count", "relaunches"),
    "blocks": ("blocks", "blocked_count", "block_count"),
}


def extract_usage(status):
    """Token counts, retries and blocks found anywhere in a `timon status` JSON.

    The daemon's status layout is not frozen, so this walks the whole document
    and returns None for what it does not find (a missing number is never 0).
    """
    found = {k: None for k in _KEYS}

    def walk(v):
        if isinstance(v, dict):
            for key, val in v.items():
                for field, names in _KEYS.items():
                    if key.lower() in names and isinstance(val, (int, float)) and found[field] is None:
                        found[field] = int(val)
                walk(val)
        elif isinstance(v, list):
            for i in v:
                walk(i)

    walk(status)
    return found


def timon(args, timeout=120, stdin=None):
    """(returncode, stdout) of a timon command; shutil.which finds timon.cmd on Windows."""
    exe = shutil.which("timon")
    if not exe:
        return 127, "timon not found on PATH"
    r = subprocess.run([exe, *args], capture_output=True, text=True, timeout=timeout, input=stdin)
    return r.returncode, (r.stdout or "") + (r.stderr if r.returncode else "")


def agent_name(backend, model, slot):
    return re.sub(r"[^a-z0-9-]+", "-", f"bench-{backend}-{model}-s{slot}".lower())


def ensure_agent(name, backend, model, role, cwd):
    """Create the agent or retarget it (backend, model, cwd) for the next trial."""
    flags = ["--backend", backend, "--model", model, "--role", role, "--cwd", str(cwd)]
    rc, _ = timon(["agent", "update", name, *flags])
    if rc == 0:
        return
    rc, out = timon(
        ["agent", "create", name, *flags, "--permission-mode", "acceptEdits",
         "--allowed-tools", ALLOWED, "--disallowed-tools", DISALLOWED],
        stdin=SYSTEM_PROMPT,
    )
    if rc != 0:
        raise RuntimeError(f"cannot create agent {name}: {out.strip()}")


def spawn(name, prompt, title):
    """Start a mission and return its id."""
    with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8") as f:
        f.write(prompt)
    try:
        rc, out = timon(["spawn", name, "--input-file", f.name, "--title", title])
    finally:
        Path(f.name).unlink(missing_ok=True)
    m = re.search(r'"mission_id"\s*:\s*"([^"]+)"', out)
    if rc != 0 or not m:
        raise RuntimeError(f"spawn failed: {out.strip()}")
    return m.group(1)


def wait(mission_id, timeout):
    """Block until the turn ends; returns (finished, assistant text)."""
    try:
        rc, out = timon(["wait", mission_id, f"--timeout={timeout}"], timeout=timeout + 60)
    except subprocess.TimeoutExpired:
        return False, ""
    return rc == 0, out


def status(mission_id):
    rc, out = timon(["status", mission_id])
    try:
        return json.loads(out) if rc == 0 else {}
    except json.JSONDecodeError:
        return {}


def kill(mission_id):
    timon(["kill", mission_id])
