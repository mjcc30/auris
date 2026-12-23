#!/usr/bin/env python3
"""Prints the section of a version in docs/en/CHANGELOG.md (#988).

Usage: python3 tools/release_notes.py 0.9.1

release.yml puts it on the page of the release. A relative link means nothing
there, so it becomes the address of the file at the tag. A version without a
section is an error: the workflow stops on it before the builds.
"""

import re
import sys
from pathlib import Path
from urllib.parse import urljoin

CHANGELOG = "docs/en/CHANGELOG.md"
ROOT = Path(__file__).resolve().parent.parent


def section(changelog, version):
    found = re.search(rf"^## {re.escape(version)}$(.*?)(?=^## |\Z)", changelog, flags=re.M | re.S)
    text = found.group(1).strip() if found else ""
    if not text:
        sys.exit(f"{CHANGELOG}: no section for {version}")
    page = f"https://github.com/mjcc30/auris/blob/v{version}/{CHANGELOG}"
    return re.sub(r"\]\(([^)\s]+)", lambda link: "](" + urljoin(page, link.group(1)), text) + "\n"


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    print(section((ROOT / CHANGELOG).read_text(encoding="utf-8"), sys.argv[1]), end="")
