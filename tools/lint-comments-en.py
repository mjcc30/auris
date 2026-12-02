#!/usr/bin/env python3
"""Ratchet lint: Rust comments must trend to English.

Flags comment lines containing accented characters — a cheap, predictable
French heuristic (English comments almost never use them). String literals
are stripped first so French UI/log strings do not count; only `//`, `///`,
`//!` and `/* ... */` comments are scanned.

Per-file counts are compared against tools/comment-lang-baseline.json:
a file fails if its count exceeds its baseline entry; files absent from the
baseline must have zero flagged lines (new code is English-only).

Regenerate the baseline only when a crate has been intentionally translated:
    python3 tools/lint-comments-en.py --write
"""
import json
import re
import sys
from pathlib import Path

ACCENT = re.compile(r"[àâäçéèêëîïôöùûüÿœæÀÂÄÇÉÈÊËÎÏÔÖÙÛÜŸŒÆ]")
ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "tools" / "comment-lang-baseline.json"
SKIP_DIRS = {"target", ".git", "node_modules"}


def comment_segments(line: str, in_block: bool):
    """Yield (text, in_block) for the comment parts of a line (strings stripped)."""
    i, n = 0, len(line)
    out = []
    while i < n:
        c = line[i]
        if c == '"':  # skip string literal
            j = i + 1
            while j < n and line[j] != '"':
                j += 2 if line[j] == "\\" else 1
            i = j + 1
            continue
        if not in_block and line.startswith("//", i):
            out.append(line[i + 2:])
            i = n
            continue
        if line.startswith("/*", i):
            end = line.find("*/", i + 2)
            if end == -1:
                out.append(line[i + 2:])
                return out, True
            out.append(line[i + 2:end])
            i = end + 2
            in_block = False
            continue
        if in_block:
            end = line.find("*/", i)
            if end == -1:
                out.append(line[i:])
                return out, True
            out.append(line[i:end])
            i = end + 2
            in_block = False
            continue
        i += 1
    return out, in_block


def scan_file(path: Path) -> int:
    flagged = 0
    in_block = False
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        segments, in_block = comment_segments(line, in_block)
        if any(ACCENT.search(seg) for seg in segments):
            flagged += 1
    return flagged


def main() -> int:
    write = "--write" in sys.argv
    files = sorted(
        p for p in (ROOT / "crates").rglob("*.rs")
        if not any(part in SKIP_DIRS for part in p.parts)
    )
    counts = {p.relative_to(ROOT).as_posix(): scan_file(p) for p in files}

    if write:
        BASELINE.write_text(
            json.dumps(counts, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )
        total = sum(counts.values())
        print(f"baseline written: {len(counts)} files, {total} flagged comment lines")
        return 0

    # normalize legacy Windows-style keys so the baseline is portable
    baseline = {k.replace("\\", "/"): v for k, v in json.loads(BASELINE.read_text(encoding="utf-8")).items()}
    failures = []
    for path, count in sorted(counts.items()):
        allowed = baseline.get(path, 0)
        if count > allowed:
            failures.append((path, count, allowed))
    if failures:
        print("FAIL: French-accented comment lines above baseline:")
        for path, count, allowed in failures:
            print(f"  {path}: {count} > baseline {allowed}")
        print("Translate the flagged comments to English, or regenerate the baseline")
        print("only if a whole crate was intentionally translated: --write")
        return 1
    total = sum(counts.values())
    base_total = sum(baseline.values())
    print(f"OK: {total} flagged comment lines (baseline {base_total}) — ratchet holds")
    return 0


if __name__ == "__main__":
    sys.exit(main())
