#!/usr/bin/env python3
"""Opt-in network smoke test for external sources (#250).

The Playwright e2e suite mocks the backend, so live sources (HLS radio,
archive.org, YouTube via yt-dlp, Jamendo) are never exercised in CI. This
script runs against a REAL running server and, for each enabled external
source:

  1. GET  /api/browse?uri=src://<id>/          (timed)
  2. pick the first audio entry (radio: the source URI itself)
  3. POST /api/player/play  {"uri": ...}
  4. wait N seconds, then GET /api/state       (status must be "playing")
  5. POST /api/player/stop

Usage:
  python3 tools/smoke_sources.py --base http://127.0.0.1:3000 --seconds 5 \
      --out smoke-report.md

Exit code 0 only if every tested source browsed AND played. The markdown
report is always written (also on failure), suitable as a CI artifact.
"""

import argparse
import json
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone

EXTERNAL_KINDS = {"radio", "archive", "youtube", "jamendo"}


def req(base, method, path, payload=None, timeout=60):
    url = base + path
    data = json.dumps(payload).encode() if payload is not None else None
    r = urllib.request.Request(
        url, data=data, method=method,
        headers={"Content-Type": "application/json"},
    )
    try:
        with urllib.request.urlopen(r, timeout=timeout) as resp:
            body = resp.read()
            return resp.status, json.loads(body) if body else None
    except urllib.error.HTTPError as e:
        body = e.read().decode(errors="replace")
        try:
            return e.code, json.loads(body)
        except ValueError:
            return e.code, {"error": body[:300]}
    except urllib.error.URLError as e:
        return 0, {"error": f"connection failed: {e.reason}"}


def smoke_source(base, src, seconds):
    """Returns a result dict for one source."""
    sid, kind = src["id"], src.get("kind")
    name = src.get("name", sid)
    res = {"id": sid, "kind": kind, "name": name, "browse_ms": None,
           "entries": None, "uri": None, "play_ms": None, "status_after": None,
           "ok": False, "error": None}
    root = f"src://{sid}/"
    t0 = time.monotonic()
    try:
        code, entries = req(base, "GET", f"/api/browse?uri={urllib.parse.quote(root, safe='')}")
    except Exception as e:  # noqa: BLE001 - report, don't crash the run
        res["error"] = f"browse exception: {e}"
        return res
    res["browse_ms"] = round((time.monotonic() - t0) * 1000)
    if code != 200 or not isinstance(entries, list):
        res["error"] = f"browse HTTP {code}: {str(entries)[:200]}"
        return res
    res["entries"] = len(entries)
    audio = [e for e in entries if e.get("is_audio")]
    uri = audio[0]["uri"] if audio else root  # radio: play the source URI itself
    res["uri"] = uri
    t0 = time.monotonic()
    code, body = req(base, "POST", "/api/player/play", {"uri": uri, "title": name})
    res["play_ms"] = round((time.monotonic() - t0) * 1000)
    if code != 200:
        res["error"] = f"play HTTP {code}: {str(body)[:200]}"
        return res
    time.sleep(seconds)
    code, state = req(base, "GET", "/api/state")
    if code == 200 and isinstance(state, dict):
        res["status_after"] = state.get("status")
        cur = state.get("current") or {}
        res["ok"] = state.get("status") == "playing" and bool(cur.get("uri") == uri or cur)
        if not res["ok"] and res["error"] is None:
            res["error"] = f"state after {seconds}s: status={state.get('status')}"
    else:
        res["error"] = f"state HTTP {code}: {str(state)[:200]}"
    req(base, "POST", "/api/player/stop", {})
    return res


def main():
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--base", default="http://127.0.0.1:3000")
    ap.add_argument("--seconds", type=int, default=5)
    ap.add_argument("--out", default="smoke-report.md")
    ap.add_argument("--only", default="",
                    help="comma-separated source kinds to test (default: all external)")
    args = ap.parse_args()

    code, sources = req(args.base, "GET", "/api/sources")
    if code != 200:
        print(f"cannot list sources: HTTP {code} {sources}", file=sys.stderr)
        return 2
    wanted = {k.strip() for k in args.only.split(",") if k.strip()}
    todo = [s for s in sources
            if s.get("enabled", True) and s.get("kind") in EXTERNAL_KINDS
            and (not wanted or s.get("kind") in wanted)]
    if not todo:
        print("no external source enabled — nothing to smoke", file=sys.stderr)
        return 2

    results = []
    for s in todo:
        print(f"[smoke] {s.get('kind')}/{s['id']} ...", flush=True)
        r = smoke_source(args.base, s, args.seconds)
        results.append(r)
        print(f"[smoke]   -> ok={r['ok']} browse={r['browse_ms']}ms "
              f"play={r['play_ms']}ms status={r['status_after']} "
              f"err={r['error']}", flush=True)

    now = datetime.now(timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
    lines = [
        f"# Smoke report — external sources (#250)",
        "",
        f"- date: {now}",
        f"- server: {args.base}",
        f"- play window: {args.seconds}s",
        "",
        "| source | kind | browse ms | entries | play ms | status after | ok | error |",
        "|---|---|---|---|---|---|---|---|",
    ]
    for r in results:
        lines.append(
            f"| {r['name']} | {r['kind']} | {r['browse_ms']} | {r['entries']} "
            f"| {r['play_ms']} | {r['status_after']} | {'PASS' if r['ok'] else 'FAIL'} "
            f"| {(r['error'] or '')[:120]} |"
        )
    lines += ["", f"verdict: {'ALL PASS' if all(r['ok'] for r in results) else 'FAILURES'}"]
    with open(args.out, "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")
    print(f"report written to {args.out}")
    return 0 if all(r["ok"] for r in results) else 1


if __name__ == "__main__":
    sys.exit(main())
