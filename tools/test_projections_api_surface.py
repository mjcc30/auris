#!/usr/bin/env python3
"""Tests for the auris-api-surface route extraction (#813).

.github/projections/auris-api-surface/extract.py parsed `.route()` calls with
a regex whose lookahead let a comment between two `.route()` calls swallow the
next route (phantom and missing entities) and truncated chained methods
(`get(..).post(..)`). The handlers argument is now scanned with balanced
parentheses, skipping strings and comments.

Run: python -m unittest discover -s tools -p 'test_*.py' -v
"""

import importlib.util
import re
import sys
import tempfile
import types
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXTRACT = ROOT / ".github" / "projections" / "auris-api-surface" / "extract.py"
METHOD = re.compile(r"\b(get|post|put|delete|patch|head|options|any)\(\s*([\w:]+)")


def run_extractor(root, files):
    """Execute extract.py against `files` (repo-relative posix paths) under `root`.

    Returns the kwargs of the extractor's result() call.
    """
    captured = {}
    projections = types.ModuleType("projections")
    projections.request = types.SimpleNamespace(root=str(root), files=lambda: sorted(files))
    projections.result = lambda **kwargs: captured.update(kwargs)
    previous = sys.modules.get("projections")
    sys.modules["projections"] = projections
    try:
        spec = importlib.util.spec_from_file_location("auris_api_surface_extract", EXTRACT)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
    finally:
        if previous is None:
            sys.modules.pop("projections", None)
        else:
            sys.modules["projections"] = previous
    return captured


def route_pairs(captured):
    """The set of (VERB, path) pairs the extractor emitted."""
    pairs = set()
    for entity_id in captured["entities"]:
        if entity_id.startswith("route:"):
            verb, path = entity_id[len("route:"):].split(" ", 1)
            pairs.add((verb, path))
    return pairs


def reference_pairs(root, files):
    """Independent balanced-parse of the same files, for comparison.

    Deliberately written apart from the extractor: strings, char literals and
    comments are skipped while balancing the parentheses of each `.route(`
    argument, then the same METHOD regex extracts the verbs.
    """
    pairs = set()
    for rel in files:
        text = (root / rel).read_text(encoding="utf-8", errors="replace")
        for match in re.finditer(r'\.route\(\s*"([^"]+)"\s*,', text):
            path = match.group(1)
            k = match.end()
            depth = 1
            start = k
            n = len(text)
            while k < n and depth:
                c = text[k]
                if c == '"':
                    k += 1
                    while k < n and text[k] != '"':
                        k += 2 if text[k] == "\\" else 1
                elif c == "'" and k + 2 < n and (text[k + 1] == "\\" or text[k + 2] == "'"):
                    k += 1
                    while k < n and text[k] != "'":
                        k += 2 if text[k] == "\\" else 1
                elif text.startswith("//", k):
                    k = text.find("\n", k)
                    if k < 0:
                        break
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
            for verb, _handler in METHOD.findall(text[start:k]):
                pairs.add((verb.upper(), path))
    return pairs


class FixtureTest(unittest.TestCase):
    """Hermetic fixtures: one fake auris-web source per test."""

    def extract(self, source):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        rel = "crates/auris-web/src/lib.rs"
        target = root / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(source, encoding="utf-8")
        return route_pairs(run_extractor(root, [rel]))

    def test_comment_between_routes_keeps_each_route(self):
        # #813: the comment must not swallow the next .route()
        pairs = self.extract(
            '''let api = Router::new()
    .route("/api/a", get(h_a))
    // queue
    .route("/api/b", get(h_b))
    .route("/api/c", post(h_c));
'''
        )
        self.assertEqual(
            pairs, {("GET", "/api/a"), ("GET", "/api/b"), ("POST", "/api/c")}
        )

    def test_comment_does_not_misattribute_the_next_route_method(self):
        pairs = self.extract(
            '''let api = Router::new()
    .route("/api/a", post(h_a))
    // section
    .route("/api/b", get(h_b));
'''
        )
        self.assertEqual(pairs, {("POST", "/api/a"), ("GET", "/api/b")})

    def test_comment_with_unbalanced_paren(self):
        pairs = self.extract(
            '''let api = Router::new()
    .route("/api/a", get(h_a))
    // see (note
    .route("/api/b", post(h_b));
'''
        )
        self.assertEqual(pairs, {("GET", "/api/a"), ("POST", "/api/b")})

    def test_chained_methods_are_all_captured(self):
        pairs = self.extract(
            '''let api = Router::new()
    .route("/api/a", get(h1).post(h2).put(h3));
'''
        )
        self.assertEqual(
            pairs, {("GET", "/api/a"), ("POST", "/api/a"), ("PUT", "/api/a")}
        )

    def test_multiline_route_with_trailing_comma(self):
        pairs = self.extract(
            '''let api = Router::new()
    .route(
        "/api/a",
        get(h1).post(h2),
    )
    .route("/api/b", get(h_b));
'''
        )
        self.assertEqual(
            pairs, {("GET", "/api/a"), ("POST", "/api/a"), ("GET", "/api/b")}
        )

    def test_closure_handler_does_not_swallow_the_next_route(self):
        # A closure handler has no `verb(name)` capture: no entity for it
        # (pre-existing METHOD behaviour), but the next route must be found.
        pairs = self.extract(
            '''let api = Router::new()
    .route(
        "/api/a",
        post(|State(s): State<AppState>| async move {
            s.engine.pause();
            Json(s.engine.state())
        }),
    )
    .route("/api/b", get(h_b));
'''
        )
        self.assertEqual(pairs, {("GET", "/api/b")})


class RealTreeTest(unittest.TestCase):
    """On the real sources, the extractor must agree with an independent parse."""

    def test_routes_match_reference_parse(self):
        files = sorted(
            p.relative_to(ROOT).as_posix()
            for p in (ROOT / "crates" / "auris-web" / "src").rglob("*.rs")
        )
        self.assertTrue(files)
        captured = run_extractor(ROOT, files)
        self.assertEqual(route_pairs(captured), reference_pairs(ROOT, files))


if __name__ == "__main__":
    unittest.main()
