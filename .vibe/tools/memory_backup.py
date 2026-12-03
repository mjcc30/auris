#!/usr/bin/env python3
"""LOCAL backup of the memory (.vibe/memory/) outside the repo — never pushed.

Copies .vibe/memory/ to ~/Documents/GitHub/auris-memory-backup/<timestamp>/
(restore possible even if the clone is lost).

Usage:
  python3 .vibe/tools/memory_backup.py            # timestamped backup
  python3 .vibe/tools/memory_backup.py --list     # list backups
  python3 .vibe/tools/memory_backup.py --restore <dir>   # restore a backup
"""
import os
import shutil
import sys
from datetime import datetime, timezone

HERE = os.path.dirname(os.path.abspath(__file__))
MEM = os.path.abspath(os.path.join(HERE, "..", "memory"))
BACKUP_ROOT = os.path.expanduser("~/Documents/GitHub/auris-memory-backup")


def main():
    args = sys.argv[1:]
    if args and args[0] in ("-h", "--help"):
        print(__doc__)
        return 0
    if not args:
        ts = datetime.now(timezone.utc).strftime("%Y%m%d-%H%M%S")
        dst = os.path.join(BACKUP_ROOT, ts)
        shutil.copytree(MEM, dst)
        print(f"backup -> {dst}")
        return 0
    if args[0] == "--list":
        if not os.path.isdir(BACKUP_ROOT):
            print("aucun backup")
            return 0
        for d in sorted(os.listdir(BACKUP_ROOT)):
            print(" ", d)
        return 0
    if args[0] == "--restore" and len(args) > 1:
        src = os.path.join(BACKUP_ROOT, args[1])
        if not os.path.isdir(src):
            print(f"backup introuvable: {src}")
            return 1
        os.makedirs(MEM, exist_ok=True)
        shutil.copytree(src, MEM, dirs_exist_ok=True)
        print(f"restauré depuis {src} -> {MEM}")
        return 0
    ts = datetime.now(timezone.utc).strftime("%Y%m%d-%H%M%S")
    dst = os.path.join(BACKUP_ROOT, ts)
    shutil.copytree(MEM, dst)
    print(f"backup -> {dst}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
