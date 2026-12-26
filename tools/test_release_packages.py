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

import importlib.util
import re
import shutil
import subprocess
import textwrap
import unittest
from pathlib import Path

from test_install_script import BASH, run_bash
from test_release_publish_guard import split_workflow

ROOT = Path(__file__).resolve().parent.parent
JOBS =split_workflow((ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8"))[1]
NIGHTLY = split_workflow((ROOT / ".github/workflows/nightly.yml").read_text(encoding="utf-8"))[1]
SCRIPT_PATH = ROOT / "packaging/windows/build-installer.ps1"
SCRIPT = SCRIPT_PATH.read_text(encoding="utf-8") if SCRIPT_PATH.exists() else ""
ISS = (ROOT / "packaging/windows/auris.iss").read_text(encoding="utf-8")
_spec = importlib.util.spec_from_file_location("packaging_lint", ROOT / "packaging/lint.py")
lint = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(lint)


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

    def test_packages_bring_the_self_update_helper(self):
        """#984: as files of the package; a script guarded by "if sudoers.d exists" missed them."""
        spec = (ROOT / "packaging/rpm/auris.spec").read_text(encoding="utf-8")
        image = (ROOT / "packaging/image/build-image.sh").read_text(encoding="utf-8")
        helper, rule = "/usr/local/sbin/auris-self-install", "/etc/sudoers.d/auris-self-install"
        self.assertIn(f'install -D -m 755 packaging/auris-self-install "$root{helper}"', JOBS["deb"])
        self.assertIn(f'install -D -m 440 packaging/auris-self-install.sudoers "$root{rule}"', JOBS["deb"])
        self.assertIn("\n          Recommends: sudo, curl\n", JOBS["deb"])
        self.assertIn(f"\n%attr(755,root,root) {helper}\n%attr(440,root,root) {rule}\n", spec)
        for package in ("sudo", "curl"):
            self.assertRegex(spec, rf"(?m)^Recommends: +{package}$")
        self.assertEqual(len(re.findall(r'(?m)^  install_self_update "\$WORK/mnt"$', image)), 2)

    def test_removing_a_package_removes_the_program_the_helper_kept(self):
        spec = (ROOT / "packaging/rpm/auris.spec").read_text(encoding="utf-8")
        for text in (spec.split("%postun")[1], JOBS["deb"].split("DEBIAN/postrm")[1]):
            self.assertIn("rm -f /usr/local/bin/auris.old\n", text)

    def test_the_service_may_run_the_helper_with_its_arguments_only(self):
        """The .deb is installed on the runner: sudo itself answers."""
        opened = JOBS["deb"].split("name: open the .deb")[1]
        for line in ('sudo -u auris sudo -n -l "$helper"\n', 'if sudo -u auris sudo -n -l "$helper" --other; then\n'):
            self.assertIn(line, opened)

    def test_the_service_may_open_the_sound_devices(self):
        """#1105: they belong to root:audio. The three copies of the unit are the same."""
        unit = (ROOT / "packaging/rpm/auris.service").read_text(encoding="utf-8")
        image = (ROOT / "packaging/image/build-image.sh").read_text(encoding="utf-8")
        self.assertIn("\nUser=auris\nGroup=auris\nSupplementaryGroups=audio\n", unit)
        self.assertEqual(unit, deb_file("etc/systemd/system/auris.service"))
        self.assertEqual(unit, re.search(r"<<'UNIT'\n(.*?)^UNIT$", image, flags=re.M | re.S).group(1))

    def test_the_installed_deb_has_sound_and_stops_when_removed(self):
        """#1105: on the runner, with the real service."""
        opened = JOBS["deb"].split("name: open the .deb")[1]
        steps = ("getent group audio", "/proc/$pid/status", "sudo apt-get remove -y auris\n", "if pgrep -x auris; then\n")
        order = [opened.index(step) for step in steps]
        self.assertEqual(order, sorted(order))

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
        # installer-win opens its package in build-installer.ps1, checked below.
        for job in ("deb", "rpm", "flatpak"):
            steps = re.split(r"^      - ", JOBS[job], flags=re.M)
            opened = [i for i, s in enumerate(steps) if s.startswith("name: open the ")]
            uploads = [i for i, s in enumerate(steps) if "actions/upload-artifact" in s]
            self.assertEqual(len(opened), 1, job)
            self.assertLess(opened[0], uploads[0], job)
            self.assertRegex(steps[opened[0]], r"auris(\.Auris)? version\b", job)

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

    def test_windows_zip_holds_the_bare_programs(self):
        lines = [l for l in JOBS["build"].splitlines() if re.search(r"\b7z a\b", l)]
        self.assertEqual(len(lines), 1)
        self.assertRegex(lines[0], r'\(cd target/\S+ \S+ \}\}/release && 7z a "\$OLDPWD/.+" auris\.exe auris-launcher\.exe\)$')
        self.assertIn("Get-ChildItem app/auris.exe, app/auris-launcher.exe", JOBS["installer-win"])

    def test_windows_installer_checksum_is_a_plain_line(self):
        """No `*` and an LF ending: Get-FileHash and WriteAllText add neither."""
        self.assertIn('WriteAllText("$PWD\\checksums-installer-win.txt", "$hash  auris-setup-x64.exe`n")', SCRIPT)
        self.assertIn(".Hash.ToLower()", SCRIPT)

    def test_windows_installer_is_written_where_it_is_read(self):
        self.assertRegex(SCRIPT, r'ISCC\.exe" .*/O"\$PWD" ')
        self.assertNotIn("choco install", SCRIPT)

    def test_windows_installer_is_opened_before_its_checksum(self):
        order = [SCRIPT.index(t) for t in ("ISCC.exe", "Start-Process", "DisplayVersion", "auris.exe\" version", "Get-FileHash")]
        self.assertEqual(order, sorted(order))

    def test_windows_installer_script_only_runs_on_a_ci_runner(self):
        """It writes in the registry: never on a developer's machine."""
        guard = SCRIPT.index("if (-not $env:RUNNER_TEMP) { throw")
        self.assertLess(guard, SCRIPT.index("ISCC.exe"))

    def test_windows_installer_starts_auris_unless_silent(self):
        """#1088: a double-click and "Next" must end on the page of Auris; CI installs silently."""
        run = ISS.split("\n[Run]\n")[1]
        self.assertIn("Flags: nowait postinstall skipifsilent\n", run)
        self.assertNotIn("unchecked", run)

    def test_windows_installer_texts_are_translated(self):
        """French and English: a literal text would show in one language to everyone."""
        texts = re.findall(r'Description: ("[^"]*")', ISS)
        self.assertEqual(len(texts), 3)
        for text in texts:
            self.assertTrue(text.startswith('"{cm:'), text)
        self.assertIn('Name: "{group}\\{cm:UninstallProgram,Auris}"', ISS)
        self.assertIn('Name: "{group}\\{cm:StopAuris}"', ISS)
        for language in ("french", "english"):
            self.assertRegex(ISS, rf"(?m)^{language}\.StopAuris=\S")

    def test_windows_installer_shows_the_auris_icon(self):
        """#1098: the installer, each shortcut and the list of installed programs."""
        icon = (ROOT / "packaging/windows/auris.ico").read_bytes()
        # Width of each image; 0 means 256.
        self.assertEqual([icon[6 + 16 * i] for i in range(icon[4])], [16, 32, 48, 0])
        self.assertIn("\nSetupIconFile=auris.ico\n", ISS)
        self.assertIn("\nUninstallDisplayIcon={app}\\auris.ico\n", ISS)
        self.assertIn('\nSource: "auris.ico"; DestDir: "{app}"', ISS)
        shortcuts = re.findall(r'^Name: .*; Filename: .*', ISS, flags=re.M)
        self.assertEqual(len(shortcuts), 4)
        for line in shortcuts:
            self.assertIn('; IconFilename: "{app}\\auris.ico"', line)

    def test_windows_installer_removes_the_old_stop_shortcut(self):
        """#1098: in both languages, an update can be installed in the other one."""
        for name in ("Quit Auris", "Quitter Auris"):
            self.assertIn(f'\nType: files; Name: "{{group}}\\{name}.lnk"\n', ISS)

    def test_windows_installer_opens_no_console_window(self):
        """#1092: everything a person can click, and the start at login, goes through the launcher."""
        programs = re.findall(r'^Name: .*?Filename: "([^"]+)"', ISS, flags=re.M)
        programs += re.findall(r'^Filename: "([^"]+)"', ISS, flags=re.M)
        self.assertEqual(len(programs), 5)
        self.assertEqual(set(programs), {"{app}\\{#MyLauncherName}", "{uninstallexe}"})
        self.assertIn('ValueData: """{app}\\{#MyLauncherName}"" start"; Flags: uninsdeletevalue', ISS)

    def test_windows_start_at_login_is_not_for_the_administrator_only(self):
        """#1092: HKCU is the account whose password was typed; only its old entry is removed there."""
        for line in ISS.splitlines():
            if line.startswith("Root: HKCU"):
                self.assertTrue(line.endswith("ValueType: none; ValueName: \"Auris\"; Flags: deletevalue"), line)
        self.assertRegex(ISS, r'(?m)^Root: HKLM; .*ValueType: string; ValueName: "Auris"')

    def test_windows_installer_script_checks_both_programs(self):
        self.assertIn('foreach ($name in "auris.exe", "auris-launcher.exe")', SCRIPT)
        # #1092: `-Wait` also waits for the server the launcher leaves behind.
        self.assertNotRegex(SCRIPT, r"Start-Process .*-Wait\b")

    def test_stable_and_nightly_share_the_installer_script(self):
        """#1088: the nightly had no installer, its steps lived in release.yml only."""
        for job in (JOBS["installer-win"], NIGHTLY["build"]):
            steps = re.split(r"^      - ", job, flags=re.M)
            run = [i for i, s in enumerate(steps) if "./packaging/windows/build-installer.ps1 " in s]
            uploads = [i for i, s in enumerate(steps) if "actions/upload-artifact" in s]
            self.assertEqual(len(run), 1)
            self.assertLess(run[0], uploads[0])
            # A window nobody can answer would hold the runner for hours.
            self.assertIn("timeout-minutes: 10\n", steps[run[0]])
            self.assertNotIn("continue-on-error", job)

    def test_nightly_publishes_the_installer_of_the_windows_leg(self):
        build = NIGHTLY["build"]
        self.assertRegex(build, r"if: contains\(matrix\.target, 'windows'\)\n(?:        .*\n)*?.*build-installer\.ps1")
        for name in ("auris-setup-x64.exe", "checksums-installer-win.txt"):
            self.assertIn(f"\n            {name}\n", build + "\n")

    @unittest.skipUnless(importlib.util.find_spec("yaml"), "PyYAML not available")
    def test_lint_finds_a_link_to_a_file_the_nightly_does_not_publish(self):
        workflow = (ROOT / ".github/workflows/nightly.yml").read_text(encoding="utf-8")
        base = "https://github.com/mjcc30/auris/releases/download/nightly/"
        page = f"[a]({base}auris-setup-x64.exe), {base}auris-x86_64-pc-windows-msvc.zip."
        self.assertEqual(lint.unpublished_nightly_links(workflow, page), ["auris-x86_64-pc-windows-msvc.zip"])


def deb_file(path):
    """A file the `deb` job writes from a heredoc."""
    return textwrap.dedent(re.search(rf"\"\$root/{path}\" <<'EOF'\n(.*?)^          EOF$", JOBS["deb"], flags=re.M | re.S).group(1))


def rpm_script(name):
    spec = (ROOT / "packaging/rpm/auris.spec").read_text(encoding="utf-8")
    return re.search(rf"^%{name}\n(.*?)(?=^%|\Z)", spec, flags=re.M | re.S).group(1)


@unittest.skipUnless(BASH, "bash is absent")
class PackageRemovalTest(unittest.TestCase):
    """#1105: the scripts of the packages run, with commands that only log."""

    STOP = ["systemctl stop auris.service", "systemctl disable auris.service"]
    DATA = "rm -rf /var/lib/auris"

    def calls(self, script, *args, home="/var/lib/auris"):
        fakes = {name: f'echo "{name} $*" >> calls' for name in ("rm", "userdel", "systemctl")}
        fakes["getent"] = f'[ "$*" = "passwd auris" ] && echo "auris:x:999:999::{home}:/bin/sh"'
        code, output, calls = run_bash(script, fakes, args)
        self.assertEqual(code, 0, output)
        return output, calls

    def test_the_service_stops_before_a_removal_and_not_before_an_update(self):
        for script, removal, update in (
            (deb_file("DEBIAN/prerm"), ("remove",), ("upgrade", "0.9.2-1")),
            (rpm_script("preun"), ("0",), ("1",)),
        ):
            with self.subTest(removal=removal):
                self.assertEqual(self.calls(script, *removal)[1], self.STOP)
                self.assertEqual(self.calls(script, *update)[1], [])

    def test_a_removal_keeps_the_data_and_the_account(self):
        for script, removal, update in (
            (deb_file("DEBIAN/postrm"), "remove", "upgrade"),
            (rpm_script("postun"), "0", "1"),
        ):
            with self.subTest(removal=removal):
                output, calls = self.calls(script, removal)
                self.assertIn("rm -f /etc/sudoers.d/auris-power", calls)
                self.assertNotIn(self.DATA, calls)
                self.assertNotIn("userdel auris", calls)
                self.assertEqual(self.calls(script, update)[1], ["systemctl daemon-reload"])
        self.assertIn("/var/lib/auris", output)  # the .rpm has no purge: it says where the data is

    def test_a_purge_deletes_only_the_account_of_the_package(self):
        script = deb_file("DEBIAN/postrm")
        for home, deleted in (("/var/lib/auris", True), ("/home/auris", False)):
            with self.subTest(home=home):
                _, calls = self.calls(script, "purge", home=home)
                self.assertEqual("userdel auris" in calls, deleted)
                self.assertIn(self.DATA, calls)


if __name__ == "__main__":
    unittest.main()
