#!/usr/bin/env python3
"""Tests for .github/workflows/docker.yml — manifest job (#524).

The `manifest` job iterates over `steps.meta.outputs.tags`, which is a
MULTILINE string (one `img:tag` per line, e.g. `edge` + `sha-xxxx`).
A raw `for t in ${{ steps.meta.outputs.tags }}; do` breaks bash with
`syntax error near unexpected token` because the embedded newline ends
the for-list — the job failed in ~0s on every main push since #491.

These tests render the step's run block with a realistic multiline tags
value and validate it with `bash -n` (red before the fix, green after).

Stdlib only (the CI `tools-tests` job runs bare `python3 -m unittest`).

Run: python3 -m unittest discover -s tools -p 'test_*.py' -v
"""

import re
import shutil
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCKER_YML = ROOT / ".github" / "workflows" / "docker.yml"

STEP_NAME = "Recréer les tags multi-arch depuis les images suffixées"
# what docker/metadata-action v6 emits on a push to main (two tags, two lines)
SAMPLE_TAGS = "ghcr.io/mjcc30/auris:edge\nghcr.io/mjcc30/auris:sha-c2dade9"


def extract_run_block(text: str, step_name: str) -> str:
    """Return the dedented body of the `run: |` block following `step_name`."""
    lines = text.splitlines()
    for i, line in enumerate(lines):
        if step_name in line:
            for j in range(i + 1, len(lines)):
                if re.match(r"^\s*run:\s*\|\s*$", lines[j]):
                    base = None
                    block = []
                    for k in range(j + 1, len(lines)):
                        raw = lines[k]
                        if raw.strip() == "":
                            block.append("")
                            continue
                        cur = len(raw) - len(raw.lstrip())
                        if base is None:
                            base = cur
                        if cur < base:
                            break
                        block.append(raw[base:])
                    return "\n".join(block)
            raise AssertionError(f"no `run: |` block after step {step_name!r}")
    raise AssertionError(f"step {step_name!r} not found in docker.yml")


def render_step() -> str:
    text = DOCKER_YML.read_text(encoding="utf-8")
    script = extract_run_block(text, STEP_NAME)
    script = script.replace("${{ github.repository_owner }}", "mjcc30")
    script = script.replace("${{ steps.meta.outputs.tags }}", SAMPLE_TAGS)
    return script


@unittest.skipUnless(shutil.which("bash"), "bash not available")
class ManifestStepTest(unittest.TestCase):
    def test_run_block_parses_with_multiline_tags(self):
        """bash -n must accept the rendered step (regression #524)."""
        script = render_step()
        # stdin bytes, not a temp file: on Windows `bash` may be WSL's, which cannot open a
        # C:\ path, and text mode would turn \n into \r\n
        proc = subprocess.run(["bash", "-n"], input=script.encode("utf-8"), capture_output=True)
        self.assertEqual(
            proc.returncode,
            0,
            f"rendered manifest step does not parse:\n{proc.stderr.decode('utf-8', 'replace')}\n--- script ---\n{script}",
        )

    def test_no_raw_for_loop_over_multiline_output(self):
        """The broken pattern must be gone (comments ignored)."""
        text = DOCKER_YML.read_text(encoding="utf-8")
        script = extract_run_block(text, STEP_NAME)
        code = "\n".join(
            l for l in script.splitlines() if not l.lstrip().startswith("#")
        )
        self.assertNotIn("for t in ${{ steps.meta.outputs.tags }}", code)

    def test_step_still_creates_multiarch_manifests(self):
        text = DOCKER_YML.read_text(encoding="utf-8")
        script = extract_run_block(text, STEP_NAME)
        self.assertIn("imagetools create", script)
        self.assertIn("-t ", script)
        # both arch-suffixed sources must be referenced
        self.assertIn("-amd64", script)
        self.assertIn("-arm64", script)


if __name__ == "__main__":
    unittest.main()
