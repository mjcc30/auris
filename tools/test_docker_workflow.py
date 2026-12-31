#!/usr/bin/env python3
"""Tests for the Docker image: docker.yml manifest job (#524), embedded UI (#947).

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

import check
from test_release_publish_guard import split_workflow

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


IMG = "ghcr.io/mjcc30/auris"
MAIN = "refs/heads/main"
RELEASE = "refs/tags/v9.8.7"
# what docker/metadata-action v6 emits on a version tag
RELEASE_TAGS = [f"{IMG}:{t}" for t in ("9.8.7", "9.8", "latest", "sha-c2dade9")]
PTAGS_STEP = "Tags suffixés par plateforme"


def run_step(step: str, ref: str, tags: list) -> str:
    """Output of a step's script for a ref, with a `docker` that only prints its arguments."""
    script = extract_run_block(DOCKER_YML.read_text(encoding="utf-8"), step)
    for expression, value in (
        ("github.repository_owner", "mjcc30"),
        ("steps.meta.outputs.tags", "\n".join(tags)),
        ("matrix.arch", "amd64"),
    ):
        script = script.replace("${{ " + expression + " }}", value)
    setup = (
        f"set -e\nGITHUB_REF={ref}\nGITHUB_REF_NAME={ref.rsplit('/', 1)[1]}\n"
        'GITHUB_OUTPUT="$(mktemp)"\ndocker() { echo "docker $*"; }\n'
    )
    # no /dev/stdout: WSL's bash, the `bash` of a Windows PATH, refuses it on a pipe
    teardown = '\ncat "$GITHUB_OUTPUT"\nrm -f "$GITHUB_OUTPUT"\n'
    proc = subprocess.run(["bash"], input=(setup + script + teardown).encode("utf-8"), capture_output=True, check=True)
    return proc.stdout.decode("utf-8")


@unittest.skipUnless(shutil.which("bash"), "bash not available")
class VersionApprovalTest(unittest.TestCase):
    """#985: the tags of a version are public only after the `release` approval."""

    def pushed(self, ref, tags):
        out = run_step(PTAGS_STEP, ref, tags)
        return out.split("list<<EOF\n")[1].split("\nEOF")[0].splitlines()

    def created(self, ref, tags):
        out = run_step(STEP_NAME, ref, tags)
        return [l.split()[5:] for l in out.splitlines() if l.startswith("docker buildx imagetools create -t ")]

    def test_before_the_approval_a_version_pushes_a_staging_tag_only(self):
        self.assertEqual(self.pushed(RELEASE, RELEASE_TAGS), [f"{IMG}:staging-v9.8.7-amd64"])

    def test_main_pushes_the_same_tags_as_before(self):
        self.assertEqual(
            self.pushed(MAIN, SAMPLE_TAGS.splitlines()),
            [f"{IMG}:edge-amd64", f"{IMG}:sha-c2dade9-amd64"],
        )

    def test_the_final_tags_of_a_version_come_from_its_staging_images(self):
        staging = f"{IMG}:staging-v9.8.7"
        self.assertEqual(
            self.created(RELEASE, RELEASE_TAGS),
            [[t, f"{staging}-amd64", f"{staging}-arm64"] for t in RELEASE_TAGS],
        )

    def test_the_final_tags_of_main_come_from_their_own_images(self):
        tags = SAMPLE_TAGS.splitlines()
        self.assertEqual(self.created(MAIN, tags), [[t, f"{t}-amd64", f"{t}-arm64"] for t in tags])

    def test_a_version_waits_for_the_release_environment_and_the_release(self):
        _, jobs = split_workflow(DOCKER_YML.read_text(encoding="utf-8"))
        approve = jobs["approve"]
        self.assertIn("\n    if: startsWith(github.ref, 'refs/tags/v')\n", approve)
        self.assertIn("\n    needs: build\n", approve)
        self.assertIn("\n    environment: release\n", approve)
        self.assertIn('gh release view "$GITHUB_REF_NAME"', approve)
        # A refused or failed approval stops the tags; the nightly image skips it.
        manifest = jobs["manifest"]
        self.assertIn("\n    needs: [build, approve]\n", manifest)
        self.assertIn(
            "if: ${{ !cancelled() && needs.build.result == 'success' && needs.approve.result == "
            "(startsWith(github.ref, 'refs/tags/v') && 'success' || 'skipped') }}",
            manifest,
        )
        self.assertNotIn("environment:", jobs["build"])


class ImageUiTest(unittest.TestCase):
    """#947: the image must embed a UI built from its own sources, not the committed ui/dist."""

    def setUp(self):
        self.dockerfile = (ROOT / "Dockerfile").read_text(encoding="utf-8")
        self.copies = [l.split() for l in self.dockerfile.splitlines() if l.startswith("COPY ")]

    def test_ui_dist_comes_from_a_stage_that_builds_it(self):
        dist = [c for c in self.copies if c[-1] == "ui/dist"]
        self.assertEqual(len(dist), 1, "expected one COPY into ui/dist")
        self.assertTrue(dist[0][1].startswith("--from="), f"ui/dist taken from the build context: {dist[0]}")
        name = dist[0][1].removeprefix("--from=")
        stage = re.search(rf"^FROM [^\n]*\bAS {name}\n(.*?)(?=^FROM |\Z)", self.dockerfile, re.M | re.S)
        self.assertIsNotNone(stage, f"no stage named {name}")
        self.assertIn("RUN npm ci", stage[1])
        self.assertIn("RUN npm run build", stage[1])

    def test_committed_bundle_is_not_in_the_build_context(self):
        ignored = (ROOT / ".dockerignore").read_text(encoding="utf-8").split()
        self.assertIn("ui/dist", ignored)

    def test_node_major_matches_the_release_workflows(self):
        image = re.findall(r"^FROM (?:--platform=\S+ )?node:(\d+)", self.dockerfile, re.M)
        for name in ("nightly.yml", "release.yml"):
            text = (ROOT / ".github" / "workflows" / name).read_text(encoding="utf-8")
            self.assertEqual(set(image), set(re.findall(r"node-version: (\d+)", text)), name)

    def test_image_files_run_these_tests(self):
        changed = (ROOT / "tools" / "ci-changed.sh").read_text(encoding="utf-8")
        for name in ("Dockerfile", ".dockerignore"):
            self.assertEqual(check.areas([name]), {"tools"}, name)
            self.assertRegex(changed, rf"(?m)^\s*[^#\n]*{re.escape(name)}[^\n]*\) tools=true")


class ImageBinaryTest(unittest.TestCase):
    """#952: the binary knows its commit, and that it runs from the image."""

    def setUp(self):
        dockerfile = (ROOT / "Dockerfile").read_text(encoding="utf-8")
        self.stages = re.split(r"^FROM ", dockerfile, flags=re.M)

    def test_git_rev_reaches_the_cargo_build(self):
        builder = next(s for s in self.stages if "cargo build" in s)
        declared = re.search(r"^ARG GIT_REV=unknown$", builder, re.M)
        self.assertIsNotNone(declared, "the build scripts read GIT_REV")
        self.assertLess(declared.start(), builder.index("cargo build"))
        # later than apt-get: a new commit must not invalidate the dependency layer
        self.assertGreater(declared.start(), builder.index("apt-get"))

    def test_runtime_marks_the_container_image(self):
        updater = (ROOT / "crates" / "auris-updater" / "src" / "by_hand.rs").read_text(encoding="utf-8")
        name = re.search(r'IMAGE_ENV: &str = "(\w+)"', updater)[1]
        self.assertRegex(self.stages[-1], rf"\b{name}=1\b")


if __name__ == "__main__":
    unittest.main()
