#!/usr/bin/env python3
"""Tests for the route gate of the e2e mock (#371, #621).

tools/check-mock-routes.mjs read lib.rs only, and the first method only: a
route moved to a module, or chained behind another one, left the check without
a word. The tools run here in a throwaway tree, then the real sources are
compared with the parser of the auris-api-surface projection.

Run: python -m unittest discover -s tools -p 'test_*.py' -v
"""

import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from test_projections_api_surface import ROOT, reference_pairs

SRC = "crates/auris-web/src"
LIST = (
    "import { readBackendRoutes } from './tools/backend-routes.mjs';"
    "for (const r of readBackendRoutes()) console.log(`${r.method} ${r.path}`);"
)
MOCK = """const GET_ROUTES = {
  "/api/a": [],
};
"""


def node(root, *args):
    return subprocess.run(["node", *args], cwd=root, capture_output=True, encoding="utf-8")


def listed(root):
    run = node(root, "--input-type=module", "-e", LIST)
    assert run.returncode == 0, run.stderr
    return run.stdout.splitlines()


class FixtureTest(unittest.TestCase):
    def tree(self, files, mock=MOCK):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / "tools").mkdir()
        shutil.copy(ROOT / "tools" / "backend-routes.mjs", root / "tools")
        # the list of known gaps belongs to the real tree
        gate = (ROOT / "tools" / "check-mock-routes.mjs").read_text(encoding="utf-8")
        start = gate.index("new Set([") + len("new Set([")
        gate = gate[:start] + gate[gate.index("]);", start):]
        (root / "tools" / "check-mock-routes.mjs").write_text(gate, encoding="utf-8")
        for rel, text in {**{f"{SRC}/{k}": v for k, v in files.items()}, "ui/e2e/mock-server.mjs": mock}.items():
            (root / rel).parent.mkdir(parents=True, exist_ok=True)
            (root / rel).write_text(text, encoding="utf-8")
        return root

    def test_a_route_of_a_module_without_a_mock_fails_the_gate(self):
        lib = 'Router::new().route("/api/a", get(a))'
        self.assertEqual(node(self.tree({"lib.rs": lib}), "tools/check-mock-routes.mjs").returncode, 0)
        root = self.tree({"lib.rs": lib, "deep/er/mod.rs": 'Router::new().route("/api/b", post(b))'})
        run = node(root, "tools/check-mock-routes.mjs")
        self.assertEqual(run.returncode, 1)
        self.assertIn("MANQUE: POST /api/b", run.stdout)

    def test_a_chained_method_without_a_mock_fails_the_gate(self):
        root = self.tree({"lib.rs": 'Router::new().route("/api/a", get(a).post(b))'})
        run = node(root, "tools/check-mock-routes.mjs")
        self.assertEqual(run.returncode, 1)
        self.assertIn("MANQUE: POST /api/a", run.stdout)

    def test_a_known_gap_that_is_mocked_or_gone_fails_the_gate(self):
        root = self.tree({"lib.rs": 'Router::new().route("/api/a", get(a))'})
        gate = root / "tools" / "check-mock-routes.mjs"
        text = gate.read_text(encoding="utf-8")
        gate.write_text(text.replace("new Set([", 'new Set(["GET /api/a", "GET /api/gone"', 1), encoding="utf-8")
        run = node(root, "tools/check-mock-routes.mjs")
        self.assertEqual(run.returncode, 1)
        self.assertIn(": GET /api/a", run.stdout)
        self.assertIn(": GET /api/gone", run.stdout)

    def test_wrapped_and_closure_handlers(self):
        root = self.tree(
            {
                "lib.rs": """Router::new()
    .route("/api/a", list_body::route(post(a)))
    // see (note
    .route(
        "/api/b",
        post(|State(s): State<AppState>| async move {
            s.map.get("(").delete(')');
        })
        .put(b),
    )
    // .route("/api/old", get(old))
    .route("/api/c", get(c));
"""
            }
        )
        self.assertEqual(listed(root), ["POST /api/a", "POST /api/b", "PUT /api/b", "GET /api/c"])

    def test_test_code_is_left_out(self):
        route = 'Router::new().route("/api/%s", get(h));'
        module = "#[cfg(test)]\nmod tests {\n    fn f() { " + route % "inline" + ' let s = r#"}"#; }\n}\n'
        root = self.tree(
            {"lib.rs": module + route % "after", "fs/tests.rs": route % "file", "fs/tests/a.rs": route % "folder"}
        )
        self.assertEqual(listed(root), ["GET /api/after"])


class RealTreeTest(unittest.TestCase):
    def test_every_route_of_the_code_map_is_read(self):
        files = [p.relative_to(ROOT).as_posix() for p in (ROOT / SRC).rglob("*.rs")]
        known = {f"{verb} {path}" for verb, path in reference_pairs(ROOT, files)}
        self.assertTrue(known)
        self.assertEqual(known - set(listed(ROOT)), set())

    def test_the_gate_passes(self):
        run = node(ROOT, "tools/check-mock-routes.mjs")
        self.assertEqual(run.returncode, 0, run.stdout)


if __name__ == "__main__":
    unittest.main()
