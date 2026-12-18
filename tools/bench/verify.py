"""Checks applied to a trial's result: hidden tests, clippy, review findings."""

import json
import os
import re
import subprocess

BLOCKING = ("blocker", "critical", "major", "high", "medium")


def parse_findings(text):
    """Last JSON array of objects in an agent's reply (fenced or bare); [] if none."""
    found, dec = [], json.JSONDecoder()
    for m in re.finditer(r"\[", text or ""):
        try:
            v, _ = dec.raw_decode(text[m.start():])
        except json.JSONDecodeError:
            continue
        if isinstance(v, list) and v and all(isinstance(i, dict) for i in v):
            found = v
    return found


def match_findings(expected, findings):
    """(ids of matched expected issues, number of false positives).

    A finding matches an expected issue when its file path ends with one of the
    issue's files and a keyword appears in its title or explanation. A finding
    matches at most one issue and an issue is matched once. A finding that
    matches nothing and whose severity is blocking is a false positive; nits
    and minors are free.
    """
    matched, used = [], set()
    for issue in expected:
        for n, f in enumerate(findings):
            if n in used:
                continue
            path = str(f.get("file", "")).replace("\\", "/")
            text = f"{f.get('title', '')} {f.get('explanation', '')}".lower()
            if any(path.endswith(x) for x in issue["files"]) and any(k.lower() in text for k in issue["keywords"]):
                matched.append(issue["id"])
                used.add(n)
                break
    fp = sum(1 for n, f in enumerate(findings) if n not in used and str(f.get("severity", "")).lower() in BLOCKING)
    return matched, fp


def run_cmd(argv, cwd, env, timeout):
    """(ok, tail of output) of a command; a timeout counts as a failure."""
    try:
        r = subprocess.run(argv, cwd=cwd, env={**os.environ, **env}, capture_output=True, text=True, timeout=timeout)
    except (OSError, subprocess.TimeoutExpired) as e:
        return False, str(e)
    return r.returncode == 0, (r.stdout + r.stderr)[-2000:]


def clippy(packages, cwd, env, timeout=1800):
    argv = ["cargo", "clippy"]
    for p in packages:
        argv += ["-p", p]
    return run_cmd(argv + ["--all-targets", "--", "-D", "warnings"], cwd, env, timeout)
