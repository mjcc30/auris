"""Extractor for the "auris-repository-map" projection.

Maps Auris source files by line count, grouped by unit: one unit per Cargo
crate (auris-core, auris-player, auris-sources, auris-library, auris-web,
auris-updater, auris-plugins, auris), the React UI (ui/) and the tooling
(tools/, packaging/, fuzz/). Each file is a treemap leaf whose value is its
line count, so oversized modules (> 500 lines, the split threshold of
AGENTS.md) stand out at a glance.

Reads the examined revision only through request.files() / request.root.
"""

import os
import posixpath

from projections import request, result

SOURCE_EXT = {
    ".rs": "rust",
    ".ts": "typescript",
    ".tsx": "typescript",
    ".js": "javascript",
    ".mjs": "javascript",
    ".cjs": "javascript",
    ".css": "css",
    ".py": "python",
    ".sh": "shell",
}
# Tracked but generated or vendored: never part of the map.
SKIP_PREFIXES = ("ui/dist/", "ui/public/", "target/", ".vibe/", ".github/projections/")
TOOLING_ROOTS = ("tools", "packaging", "fuzz")
SPLIT_THRESHOLD = 500


def unit_of(path):
    """Return (unit id, unit label, unit root dir) or None when out of scope."""
    parts = path.split("/")
    if parts[0] == "crates" and len(parts) > 2:
        return f"crate:{parts[1]}", parts[1], f"crates/{parts[1]}"
    if parts[0] == "ui":
        return "unit:ui", "ui", "ui"
    if parts[0] in TOOLING_ROOTS:
        return "unit:tooling", "tooling", ""
    return None


def count_lines(path):
    full = os.path.join(request.root, *path.split("/"))
    try:
        with open(full, "rb") as handle:
            data = handle.read()
    except OSError:
        return None
    if not data:
        return 0
    return data.count(b"\n") + (0 if data.endswith(b"\n") else 1)


entities = {}
relationships = []


def add_contains(parent, child):
    relationships.append(
        {"id": f"contains:{parent}->{child}", "kind": "contains", "from": parent, "to": child}
    )


def ensure_dir(unit_id, unit_root, directory):
    """Create directory entities from the unit down to `directory`; return its id."""
    if directory in ("", unit_root):
        return unit_id
    parent_dir = posixpath.dirname(directory)
    if unit_root and not (parent_dir + "/").startswith(unit_root + "/"):
        parent_dir = unit_root
    parent_id = ensure_dir(unit_id, unit_root, parent_dir)
    dir_id = f"dir:{directory}"
    if dir_id not in entities:
        entities[dir_id] = {
            "kind": "directory",
            "label": posixpath.basename(directory) + "/",
            "data": {"path": directory},
        }
        add_contains(parent_id, dir_id)
    return dir_id


for path in sorted(request.files()):
    ext = posixpath.splitext(path)[1]
    if ext not in SOURCE_EXT or path.startswith(SKIP_PREFIXES) or "/node_modules/" in path:
        continue
    unit = unit_of(path)
    if unit is None:
        continue
    unit_id, unit_label, unit_root = unit
    lines = count_lines(path)
    if lines is None:
        continue
    if unit_id not in entities:
        entities[unit_id] = {
            "kind": "package" if unit_id.startswith("crate:") else "module",
            "label": unit_label,
            "data": {"path": unit_root or "."},
        }
    parent_id = ensure_dir(unit_id, unit_root, posixpath.dirname(path))
    file_id = f"file:{path}"
    entities[file_id] = {
        "kind": "file",
        "label": posixpath.basename(path),
        "data": {
            "value": lines,
            "unit": "lines",
            "language": SOURCE_EXT[ext],
            "path": path,
            "oversized": lines > SPLIT_THRESHOLD,
        },
        "evidence": [{"kind": "file", "source": path}],
    }
    add_contains(parent_id, file_id)

result(entities=entities, relationships=relationships, schema="treemap/v0")
