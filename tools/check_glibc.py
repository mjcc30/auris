#!/usr/bin/env python3
"""Fail when a Linux program needs a glibc above Debian 12's 2.36 (#1223).

Usage: check_glibc.py PROGRAM...
A weak version does not stop the program from starting: reported, not refused.
"""

import os
import re
import subprocess
import sys

LIMIT = (2, 36)
# An entry of the "Version needs" section of `readelf -V --wide`.
NEED = re.compile(r"Name: GLIBC_(\d+(?:\.\d+)+)\s+Flags: (.*?)\s+Version:")


def check(text):
    """(required, weak) versions above LIMIT. ValueError when readelf names no glibc."""
    needs = NEED.findall(text)
    if not needs:
        raise ValueError("no GLIBC version in the readelf output")
    above = [(v, "WEAK" in flags) for v, flags in needs if tuple(map(int, v.split("."))) > LIMIT]
    return [v for v, weak in above if not weak], [v for v, weak in above if weak]


def main(programs):
    if not programs:
        sys.exit("usage: check_glibc.py PROGRAM...")
    failed = False
    for program in programs:
        out = subprocess.run(
            ["readelf", "-V", "--wide", program],
            check=True, capture_output=True, text=True, env={**os.environ, "LC_ALL": "C"},
        ).stdout
        required, weak = check(out)
        limit = "%d.%d" % LIMIT
        for version in weak:
            print(f"::notice::{program}: weak GLIBC_{version}, above {limit}: accepted")
        for version in required:
            print(f"::error::{program}: requires GLIBC_{version}, above {limit}")
        if not required:
            print(f"{program}: starts with glibc {limit}")
        failed = failed or bool(required)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main(sys.argv[1:])
