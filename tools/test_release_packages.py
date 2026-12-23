#!/usr/bin/env python3
"""The packaging jobs of release.yml build from the archives of the same run.

The publishing job needs all of them, so one failure publishes nothing. Found by
replaying the jobs before v0.9.1, none of which had ever succeeded on a tag:

- flatpak downloaded the archive from the release that was still to be created;
- rpm looked for a top-level folder the archive does not have, then uploaded
  `auris_*.rpm` while rpmbuild writes `auris-<version>`;
- the Windows .zip held `target/<target>/release/auris.exe`, not `auris.exe`;
- the Windows installer was written next to its script, not where it is read.

Since #988 a pull request that touches them runs these jobs too.

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`).
"""

import re
import shutil
import subprocess
import textwrap
import unittest
from pathlib import Path

from test_release_publish_guard import split_workflow

ROOT = Path(__file__).resolve().parent.parent
JOBS = split_workflow((ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8"))[1]


class ReleasePackagesTest(unittest.TestCase):
    def test_flatpak_takes_the_archive_of_the_run(self):
        job = JOBS["flatpak"]
        self.assertRegex(job, r"name: auris-x86_64-unknown-linux-gnu\.tar\.gz\n\s+path: packaging/flatpak\n")
        self.assertRegex(job, r'update-flatpak\.py "\$VERSION" --local\n')

    def test_flatpak_does_not_need_the_system_installation(self):
        for line in JOBS["flatpak"].splitlines():
            if re.search(r"flatpak (remote-add|install)|flatpak-builder --", line):
                self.assertIn("--user", line)

    def test_flatpak_manifest_fits_the_archive(self):
        manifest = (ROOT / "packaging/flatpak/audio.auris.Auris.yml").read_text(encoding="utf-8")
        self.assertIn("strip-components: 0", manifest)
        self.assertNotIn("dest: /app", manifest)
        self.assertNotIn("--socket=pipewire", manifest)

    def test_rpm_uploads_the_file_it_builds(self):
        job = JOBS["rpm"]
        self.assertIn('/auris-$V-1.${{ matrix.arch }}.rpm"', job)
        self.assertRegex(job, r"path: \|\n\s+auris-\*\.rpm\n\s+auris-\*\.rpm\.sha256\n")
        self.assertIn("rpmbuild -bb --target ${{ matrix.arch }}", job)

    def test_rpm_spec_fits_the_archive_of_another_architecture(self):
        spec = (ROOT / "packaging/rpm/auris.spec").read_text(encoding="utf-8")
        self.assertRegex(spec, r"(?m)^%setup -q -c$")
        self.assertRegex(spec, r"(?m)^%global __strip /bin/true$")

    def test_rpm_builds_no_debug_package(self):
        """#988: rpm 6 (Ubuntu 26.04, ubuntu-latest) adds one, empty here, and fails on it."""
        spec = (ROOT / "packaging/rpm/auris.spec").read_text(encoding="utf-8")
        self.assertRegex(spec, r"(?m)^%global debug_package %\{nil\}$")

    def test_packages_take_the_version_of_the_version_job(self):
        """#988: on a pull request github.ref_name is `<n>/merge`, a wrong path and a wrong version."""
        self.assertNotIn("github.ref_name", "".join(JOBS.values()))
        for job in ("deb", "rpm", "installer-win", "flatpak"):
            self.assertIn("\n    needs: [version, build]\n", JOBS[job], job)
            given = re.findall(r"^          VERSION: (.+)$", JOBS[job], flags=re.M)
            self.assertEqual(set(given), {"v${{ needs.version.outputs.version }}"}, job)

    def test_every_package_is_opened_before_it_is_uploaded(self):
        for job in ("deb", "rpm", "installer-win", "flatpak"):
            steps = re.split(r"^      - ", JOBS[job], flags=re.M)
            opened = [i for i, s in enumerate(steps) if s.startswith("name: open the ")]
            uploads = [i for i, s in enumerate(steps) if "actions/upload-artifact" in s]
            self.assertEqual(len(opened), 1, job)
            self.assertLess(opened[0], uploads[0], job)
            self.assertRegex(steps[opened[0]], r"auris(\.exe\"|\.Auris)? version\b", job)

    @unittest.skipUnless(shutil.which("bash"), "bash not available")
    def test_a_tag_that_is_not_the_version_of_the_code_stops_before_the_builds(self):
        self.assertIn("\n    needs: version\n", JOBS["ui"])
        self.assertIn("\n    needs: ui\n", JOBS["build"])
        step = re.search(r"\n        id: version\n(?:        .*\n)*?        run: \|\n((?:          .*\n)+)", JOBS["version"] + "\n")
        script = textwrap.dedent(step.group(1))
        # All in the script: on Windows `bash` may be WSL's, which gets no environment and no C:\ path.
        setup = (
            'tmp="$(mktemp -d)"; trap \'rm -rf "$tmp"\' EXIT; cd "$tmp"; mkdir -p crates/auris\n'
            "cat > crates/auris/Cargo.toml <<'TOML'\n"
            '[package]\nname = "auris"\nversion = "1.2.3"\n\n[dependencies.x]\nversion = "9.9.9"\nTOML\n'
            "GITHUB_OUTPUT=out\n"
        )
        for ref_type, ref_name, passes in (
            ("tag", "v1.2.3", True),
            ("tag", "v1.2.4", False),
            ("tag", "v1.2.3-rc1", False),
            ("branch", "988/merge", True),
        ):
            with self.subTest(ref_name):
                given = f"{setup}GITHUB_REF_TYPE={ref_type}; GITHUB_REF_NAME={ref_name}\n{script}\ncat out\n"
                proc = subprocess.run(["bash", "-eo", "pipefail"], input=given.encode("utf-8"), capture_output=True)
                self.assertEqual(proc.returncode == 0, passes, proc)
                self.assertEqual(b"version=1.2.3\n" in proc.stdout, passes, proc)

    def test_windows_zip_holds_the_bare_program(self):
        lines = [l for l in JOBS["build"].splitlines() if re.search(r"\b7z a\b", l)]
        self.assertEqual(len(lines), 1)
        self.assertRegex(lines[0], r'\(cd target/\S+ \S+ \}\}/release && 7z a "\$OLDPWD/.+" auris\.exe\)$')
        self.assertIn("Get-ChildItem app/auris.exe", JOBS["installer-win"])

    def test_windows_installer_checksum_is_a_plain_line(self):
        steps = re.split(r"^      - ", JOBS["installer-win"], flags=re.M)
        step = next(s for s in steps if "sha256sum auris-setup-x64.exe" in s)
        self.assertIn("shell: bash", step)
        self.assertIn("sed 's/ \\*/  /'", step)

    def test_windows_installer_is_written_where_it_is_read(self):
        job = JOBS["installer-win"]
        self.assertRegex(job, r'ISCC\.exe" .*/O"\$PWD" ')
        self.assertNotIn("choco install", job)


if __name__ == "__main__":
    unittest.main()
