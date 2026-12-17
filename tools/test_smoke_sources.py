#!/usr/bin/env python3
"""Tests for tools/smoke_sources.py (#250), without a running server.

Run: python3 -m unittest discover -s tools -p 'test_*.py' -v
"""

import importlib.util
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("smoke_sources", ROOT / "tools" / "smoke_sources.py")
smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke)


class SmokeSourceTest(unittest.TestCase):
    def run_with_browse_error(self, src):
        with mock.patch.object(smoke, "req", return_value=(500, {"error": "boom"})):
            return smoke.smoke_source("http://x", src, 0)

    def test_name_falls_back_to_id(self):
        res = self.run_with_browse_error({"id": "hls-test", "kind": "radio"})
        self.assertEqual(res["name"], "hls-test")
        self.assertEqual(res["error"], "browse HTTP 500: {'error': 'boom'}")

    def test_name_is_kept_when_given(self):
        res = self.run_with_browse_error({"id": "a", "kind": "archive", "name": "Archive.org"})
        self.assertEqual(res["name"], "Archive.org")


if __name__ == "__main__":
    unittest.main()
