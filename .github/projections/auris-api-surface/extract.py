"""Extractor for the "auris-api-surface" projection.

Two surfaces that must move together:
  * the TypeScript exports of the UI (ui/src, tests and stories excluded);
  * the HTTP routes the auris-web crate exposes (axum `.route("/path", get(h))`),
    REST /api/*, Subsonic /rest/* and the Volumio v1 compatibility layer.

TypeScript exports are parsed with regular expressions, routes with a
balanced-parentheses scan: nothing is compiled or executed.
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


def route_calls(text):
    """Yield (path, handlers, start) for each `.route("path", <handlers>)` call.

    The handlers argument is scanned with balanced parentheses, skipping
    strings and comments: a comment between two `.route()` calls or chained
    methods like `get(..).post(..)` can no longer swallow or truncate a
    neighbouring route (#813).
    """
    n = len(text)
    i = 0
    while True:
        start = text.find(".route(", i)
        if start < 0:
            return
        k = start + len(".route(")
        while k < n and text[k] in " \t\r\n":
            k += 1
        if k >= n or text[k] != '"':
            i = start + 1
            continue
        k += 1
        path_start = k
        while k < n and text[k] != '"':
            k += 2 if text[k] == "\\" else 1
        if k >= n:
            return
        path = text[path_start:k]
        k += 1
        while k < n and text[k] in " \t\r\n":
            k += 1
        if k >= n or text[k] != ",":
            i = start + 1
            continue
        k += 1
        while k < n and text[k] in " \t\r\n":
            k += 1
        handlers_start = k
        depth = 1
        while k < n and depth:
            c = text[k]
            if c == '"':
                k += 1
                while k < n and text[k] != '"':
                    k += 2 if text[k] == "\\" else 1
            elif text.startswith("//", k):
                newline = text.find("\n", k)
                k = n if newline < 0 else newline
                continue
            elif text.startswith("/*", k):
                end = text.find("*/", k + 2)
                k = n if end < 0 else end + 2
                continue
            elif c == "(":
                depth += 1
            elif c == ")":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        if depth:
            i = start + 1
            continue
        yield path, text[handlers_start:k], start
        i = k + 1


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
    for route_path, handlers, start in route_calls(text):
        methods = METHOD.findall(handlers)
        if not methods:
            continue
        mod_id = f"module:{path}"
        module(mod_id, "auris-web/" + path.removeprefix("crates/auris-web/src/"), path, "http")
        line = text.count("\n", 0, start) + 1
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
