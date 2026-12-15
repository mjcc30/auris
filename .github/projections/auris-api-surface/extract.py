"""Extractor for the "auris-api-surface" projection.

Two surfaces that must move together:
  * the TypeScript exports of the UI (ui/src, tests and stories excluded);
  * the HTTP routes the auris-web crate exposes (axum `.route("/path", get(h))`),
    REST /api/*, Subsonic /rest/* and the Volumio v1 compatibility layer.

Source is parsed with regular expressions: nothing is compiled or executed.
"""

import os
import posixpath
import re

from projections import request, result

TS_EXPORT = re.compile(
    r"^export\s+(?:default\s+)?(?:declare\s+)?(?:async\s+)?"
    r"(function\*?|const|let|class|interface|type|enum|abstract\s+class)\s+([A-Za-z_$][\w$]*)",
    re.MULTILINE,
)
KIND_OF = {
    "function": "function",
    "function*": "function",
    "const": "export",
    "let": "export",
    "class": "class",
    "abstract class": "class",
    "interface": "interface",
    "type": "type",
    "enum": "enum",
}
ROUTE = re.compile(r"\.route\(\s*\"([^\"]+)\"\s*,\s*(.+?)\)\s*(?=\.|;|$|\n\s*\))", re.DOTALL)
METHOD = re.compile(r"\b(get|post|put|delete|patch|head|options|any)\(\s*([\w:]+)")


def read(path):
    with open(os.path.join(request.root, *path.split("/")), encoding="utf-8", errors="replace") as handle:
        return handle.read()


def first_line_signature(text, start, kind):
    """The declaration's first line, without its body or initializer."""
    line = text[start:].split("\n", 1)[0].strip()
    line = line.split(" {", 1)[0]
    if kind == "export":
        line = line.split(" =", 1)[0]
    return line.rstrip("{ ").strip()[:160]


def is_ui_source(path):
    if not path.startswith("ui/src/") or posixpath.splitext(path)[1] not in (".ts", ".tsx"):
        return False
    base = posixpath.basename(path)
    return not (
        ".test." in base or ".stories." in base or "/stories/" in path or base.endswith(".d.ts")
    )


entities = {}
relationships = []


def module(module_id, label, path, surface):
    if module_id not in entities:
        entities[module_id] = {
            "kind": "module",
            "label": label,
            "data": {"path": path, "surface": surface},
            "evidence": [{"kind": "file", "source": path}],
        }


files = sorted(request.files())

for path in filter(is_ui_source, files):
    text = read(path)
    for match in TS_EXPORT.finditer(text):
        kind = KIND_OF[re.sub(r"\s+", " ", match.group(1))]
        name = match.group(2)
        mod_id = f"module:{path}"
        module(mod_id, path.removeprefix("ui/src/"), path, "typescript")
        ent_id = f"ts:{path}#{name}"
        line = text.count("\n", 0, match.start()) + 1
        entities[ent_id] = {
            "kind": kind,
            "label": name,
            "data": {
                "signature": first_line_signature(text, match.start(), kind),
                "surface": "typescript",
                "path": path,
            },
            "evidence": [{"kind": "file", "source": path, "location": {"line": line}}],
        }
        relationships.append(
            {"id": f"contains:{mod_id}->{ent_id}", "kind": "contains", "from": mod_id, "to": ent_id}
        )

for path in files:
    if not (path.startswith("crates/auris-web/src/") and path.endswith(".rs")):
        continue
    text = read(path)
    for match in ROUTE.finditer(text):
        route_path, handlers = match.group(1), match.group(2)
        methods = METHOD.findall(handlers)
        if not methods:
            continue
        mod_id = f"module:{path}"
        module(mod_id, "auris-web/" + path.removeprefix("crates/auris-web/src/"), path, "http")
        line = text.count("\n", 0, match.start()) + 1
        for method, handler in methods:
            verb = method.upper()
            ent_id = f"route:{verb} {route_path}"
            if ent_id in entities:
                continue
            family = (
                "subsonic" if route_path.startswith("/rest")
                else "volumio-v1" if route_path.startswith("/api/v1")
                else "rest" if route_path.startswith("/api")
                else "other"
            )
            entities[ent_id] = {
                "kind": "function",
                "label": f"{verb} {route_path}",
                "data": {
                    "signature": f"{verb} {route_path} -> {handler}",
                    "surface": "http",
                    "family": family,
                    "handler": handler,
                    "path": path,
                },
                "evidence": [{"kind": "file", "source": path, "location": {"line": line}}],
            }
            relationships.append(
                {"id": f"contains:{mod_id}->{ent_id}", "kind": "contains", "from": mod_id, "to": ent_id}
            )

result(entities=entities, relationships=relationships, schema="api/v0")
