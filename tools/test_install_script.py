#!/usr/bin/env python3
"""install.sh downloads only what the release workflows publish (#982), and
without an option the account that runs it decides the mode (#1041).

The script stopped half-way on x86_64: it asked for a yt-dlp file that is not
published. It also refused armv7l, although an armv7 archive is published.

Stdlib only (CI `tools-tests` job runs bare `python3 -m unittest`). install.sh
is never run whole here: it installs on the machine that runs it. Some of its
blocks, and uninstall.sh, are run in bash, with a PATH that holds fake tools
only.
"""

import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from test_release_publish_guard import split_workflow

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = (ROOT / "install.sh").read_text(encoding="utf-8")
UNINSTALL = (ROOT / "uninstall.sh").read_text(encoding="utf-8")
WORKFLOWS = ("nightly.yml", "release.yml")
TARGET = "${{ matrix.target }}"
BASH = shutil.which("bash")
# The bash.exe of System32 or WindowsApps starts WSL: it runs in another
# system, which does not see the fake tools. Count it as no bash at all.
if BASH and Path(BASH).parent.name.lower() in ("system32", "windowsapps"):
    BASH = None
RELEASES = "https://github.com/mjcc30/auris/releases"


def block(start, end):
    """The part of install.sh from the line `start` up to the line `end`."""
    return re.search(f"^{start}$.*?(?=^{end})", SCRIPT, flags=re.M | re.S).group(0)


def run_block(body, fakes, args=()):
    """Run `body` after the script's own options and helpers."""
    return run_bash(f'{block("set -euo pipefail", "if ")}\n{body}', fakes, args)


def run_bash(body, fakes, args=()):
    """Run `body` with a PATH that holds the fake tools only. Returns the
    result and the calls they logged."""
    with tempfile.TemporaryDirectory() as tmp:
        for name, code in fakes.items():
            fake = Path(tmp, name)
            fake.write_text(f"#!/bin/sh\n{code}\n", encoding="utf-8", newline="\n")
            fake.chmod(0o755)
        script = f'PATH="$PWD"\n{body}\necho reached-the-end\n'
        result = subprocess.run(
            [BASH, "-s", "--", *args],
            input=script.encode(),
            capture_output=True,
            cwd=tmp,
            timeout=30,
        )
        calls = Path(tmp, "calls")
        logged = calls.read_text(encoding="utf-8").splitlines() if calls.exists() else []
    output = (result.stdout + result.stderr).decode(errors="replace")
    return result.returncode, output, logged


def build_job(name):
    text = (ROOT / ".github" / "workflows" / name).read_text(encoding="utf-8")
    return split_workflow(text)[1]["build"]


def published_linux_targets(name):
    return set(re.findall(r"^ +- target: (\S+-linux-\S+)$", build_job(name), flags=re.M))


def accepted_targets():
    """`uname -m` value -> target triple, from the script's `case` arms."""
    arms = re.findall(r'^ +([\w|]+)\) +asset_arch="([\w-]+)"', SCRIPT, flags=re.M)
    return {machine: target for machines, target in arms for machine in machines.split("|")}


class InstallScriptTest(unittest.TestCase):
    def test_accepts_every_published_linux_build(self):
        accepted = accepted_targets()
        for machine in ("x86_64", "aarch64", "armv7l"):
            self.assertIn(machine, accepted)
        for name in WORKFLOWS:
            self.assertEqual(set(accepted.values()), published_linux_targets(name), name)

    def test_downloads_the_published_names(self):
        archive = re.search(r'^asset="(.+)"$', SCRIPT, flags=re.M).group(1)
        checksums = re.search(r'\$base/(checksums-[^"]+)"', SCRIPT).group(1)
        for name in WORKFLOWS:
            job = build_job(name)
            for target in accepted_targets().values():
                for wanted in (archive, checksums):
                    wanted = wanted.replace("$BIN_NAME", "auris").replace("$asset_arch", target)
                    template = wanted.replace(target, TARGET)
                    self.assertIn(f'"{template}"', job, f"{name} does not publish {wanted}")

    def test_downloads_releases_of_this_repository_only(self):
        """yt-dlp is fetched by Auris itself, with its checksum (#832)."""
        self.assertEqual(set(re.findall(r"github\.com/([^\s\"']+?)/releases", SCRIPT)), {"$REPO"})

    def test_apt_get_leaves_the_piped_script_alone(self):
        """`curl ... | sudo bash`: apt-get read the rest of the script from
        stdin, and the install ended half-way with status 0."""
        calls = re.findall(r"^ *apt-get .*$", SCRIPT, flags=re.M)
        self.assertTrue(calls)
        for call in calls:
            self.assertRegex(call, r"</dev/null($| \|\| )")

    def test_auris_fetches_yt_dlp_for_every_accepted_build(self):
        source = (ROOT / "crates/auris-sources/src/ytdlp/mod.rs").read_text(encoding="utf-8")
        for target in accepted_targets().values():
            arch = "arm" if target.startswith("armv7") else target.split("-")[0]
            self.assertIn(f'("linux", "{arch}") => Some(', source, target)


def fake_id(uid):
    """`id -u` gives `uid`; any other question is about a user that exists."""
    return f'[ "$1" != -u ] || echo {uid}'


@unittest.skipUnless(BASH, "bash is absent")
class InstallModeTest(unittest.TestCase):
    """`curl ... | sudo bash`, the published command, gives no option (#1041)."""

    def mode(self, uid, *args):
        body = block("set -euo pipefail", "# --- Detection") + 'echo "$MODE in $INSTALL_DIR"'
        code, output, _ = run_bash(body, {"id": fake_id(uid)}, args)
        return code, output

    def test_root_without_an_option_does_the_system_install(self):
        code, output = self.mode(0)
        self.assertEqual(code, 0, output)
        self.assertIn("system in /usr/local/bin\n", output)
        self.assertRegex(output, r"\[auris\].*--system.*--user")

    def test_user_without_an_option_does_the_user_install(self):
        code, output = self.mode(1000)
        self.assertEqual(code, 0, output)
        self.assertRegex(output, r"user in .*/\.local/bin\n")
        self.assertRegex(output, r"\[auris\].*--user.*--system")

    def test_the_channel_does_not_change_the_mode(self):
        code, output = self.mode(0, "--nightly")
        self.assertEqual(code, 0, output)
        self.assertIn("system in /usr/local/bin\n", output)

    def test_an_explicit_mode_is_obeyed_without_a_word(self):
        for uid, option in ((0, "--system"), (1000, "--user")):
            with self.subTest(option=option):
                code, output = self.mode(uid, option)
                self.assertEqual(code, 0, output)
                self.assertIn(f"{option[2:]} in ", output)
                self.assertNotIn("[auris]", output)

    def test_an_explicit_mode_of_the_other_account_is_refused(self):
        for uid, option in ((0, "--user"), (1000, "--system")):
            with self.subTest(option=option):
                code, output = self.mode(uid, option)
                self.assertEqual(code, 1, output)
                self.assertIn("ERREUR", output)
                self.assertNotIn("reached-the-end", output)


@unittest.skipUnless(BASH, "bash is absent")
class UninstallTest(unittest.TestCase):
    """The whole script runs: `rm`, `userdel` and `systemctl` only log."""

    def uninstall(self, uid, *args, home="/var/lib/auris"):
        fakes = {name: f'echo "{name} $*" >> calls' for name in ("rm", "userdel", "systemctl")}
        fakes["getent"] = f'[ "$*" = "passwd auris" ] && echo "auris:x:999:999::{home}:/bin/sh"'
        return run_bash(UNINSTALL, {"id": fake_id(uid), **fakes}, args)

    def test_root_without_an_option_removes_the_system_install(self):
        code, output, calls = self.uninstall(0)
        self.assertEqual(code, 0, output)
        self.assertRegex(output, r"\[auris\].*--system.*--user")
        self.assertIn("systemctl stop auris.service", calls)
        self.assertIn("/var/lib/auris", output)

    def test_the_data_goes_with_purge_only(self):
        for args in ((), ("--system",)):
            with self.subTest(args=args):
                _, output, calls = self.uninstall(0, *args)
                self.assertNotIn("rm -rf /var/lib/auris", calls, output)
                self.assertNotIn("userdel auris", calls, output)
                _, output, calls = self.uninstall(0, *args, "--purge")
                self.assertIn("rm -rf /var/lib/auris", calls, output)
                self.assertIn("userdel auris", calls, output)

    def test_an_account_that_was_there_before_stays(self):
        """#1105: its home is not the data folder, it can be someone's login."""
        code, output, calls = self.uninstall(0, "--purge", home="/home/auris")
        self.assertEqual(code, 0, output)
        self.assertNotIn("userdel auris", calls, output)
        self.assertIn("rm -rf /var/lib/auris", calls, output)

    def test_the_self_update_helper_goes_with_the_system_install(self):
        """#984: its sudoers rule and the program it kept, too."""
        _, output, calls = self.uninstall(0)
        removed = {word for call in calls if call.startswith("rm -f ") for word in call.split()[2:]}
        helper = {"/usr/local/sbin/auris-self-install", "/etc/sudoers.d/auris-self-install"}
        self.assertLessEqual(helper | {"/usr/local/bin/auris.old"}, removed, output)
        _, output, calls = self.uninstall(1000)
        self.assertFalse([call for call in calls if "self-install" in call], output)

    def test_user_without_an_option_removes_the_user_install(self):
        code, output, calls = self.uninstall(1000)
        self.assertEqual(code, 0, output)
        self.assertRegex(output, r"\[auris\].*--user.*--system")
        self.assertIn("systemctl --user stop auris.service", calls)
        self.assertRegex(output, r"/\.local/share/auris ")

    def test_an_explicit_mode_is_obeyed_without_a_word(self):
        for uid, option, stop in (
            (0, "--system", "systemctl stop auris.service"),
            (0, "--user", "systemctl --user stop auris.service"),
            (1000, "--user", "systemctl --user stop auris.service"),
        ):
            with self.subTest(uid=uid, option=option):
                code, output, calls = self.uninstall(uid, option)
                self.assertEqual(code, 0, output)
                self.assertIn(stop, calls)
                self.assertNotIn("--system", output)
                self.assertNotIn("--user", output)

    def test_system_is_refused_without_root(self):
        code, output, calls = self.uninstall(1000, "--system")
        self.assertEqual(code, 1, output)
        self.assertIn("ERREUR", output)
        self.assertEqual(calls, [])


@unittest.skipUnless(BASH, "bash is absent")
class ReleaseSelectionTest(unittest.TestCase):
    def select(self, answer, status=0, args=()):
        curl = f"echo \"$*\" >> calls\nprintf '%s' '{answer}'\nexit {status}"
        body = block('version="nightly"', "asset=") + 'echo "version=$version"'
        return run_block(body, {"curl": curl}, args)

    def assert_selects(self, answer, version):
        code, output, calls = self.select(answer)
        self.assertEqual(code, 0, output)
        self.assertIn(f"version={version}\n", output)
        self.assertEqual(len(calls), 1, calls)
        self.assertTrue(calls[0].endswith(f"{RELEASES}/latest"), calls[0])

    def test_redirect_to_a_tag_gives_that_tag(self):
        self.assert_selects(f"302 {RELEASES}/tag/v1.2.3", "v1.2.3")

    def test_redirect_to_the_release_list_gives_nightly(self):
        self.assert_selects(f"302 {RELEASES}", "nightly")

    def test_any_other_answer_stops_before_the_install(self):
        answers = [("000 ", 6)] + [(f"{http} ", 0) for http in (403, 404, 429, 503, 200)]
        for answer, status in answers:
            with self.subTest(answer=answer):
                code, output, _ = self.select(answer, status)
                self.assertEqual(code, 1, output)
                self.assertIn("ERREUR", output)
                self.assertNotIn("reached-the-end", output)
        # The block that stops the script comes before anything is installed.
        start = SCRIPT.index('version="nightly"')
        for step in ("apt-get ", "install -m 755", "useradd"):
            self.assertLess(start, SCRIPT.index(step), step)

    def test_nightly_asks_nothing(self):
        code, output, calls = self.select("503 ", args=("--nightly",))
        self.assertEqual(code, 0, output)
        self.assertIn("version=nightly\n", output)
        self.assertEqual(calls, [])


@unittest.skipUnless(BASH, "bash is absent")
class SystemPackagesTest(unittest.TestCase):
    """`--system` on an x86_64 machine with no ALSA, ffmpeg nor python3."""

    def install(self, *broken):
        """`broken`: the apt-get arguments that make a call fail."""
        apt_get = (
            'echo "$*" >> calls\n'
            f'for a in "$@"; do case " {" ".join(broken)} " in *" $a "*) exit 100 ;; esac; done'
        )
        fakes = {
            "apt-get": apt_get,
            "apt-cache": "exit 0",
            "ldd": "echo 'libasound.so.2 => not found'",
        }
        body = (
            "MODE=system asset_arch=x86_64-unknown-linux-gnu tmpbin=/nowhere\n"
            + block(r"missing=\(\)", "# --- Installation du binaire")
        )
        code, output, calls = run_block(body, fakes)
        installed = [
            package
            for call in calls
            if call.startswith("install ") and not set(call.split()) & set(broken)
            for package in call.split()
            if package not in ("install", "-y", "-qq")
        ]
        return code, output, installed

    def test_installs_what_is_missing(self):
        code, output, installed = self.install()
        self.assertEqual(code, 0, output)
        self.assertEqual(set(installed), {"libasound2t64", "ffmpeg", "python3"})
        self.assertNotIn("ATTENTION", output)

    def test_a_broken_repository_is_only_a_warning(self):
        code, output, installed = self.install("update")
        self.assertEqual(code, 0, output)
        self.assertEqual(set(installed), {"libasound2t64", "ffmpeg", "python3"})
        self.assertIn("ATTENTION", output)

    def test_stops_when_alsa_cannot_be_installed(self):
        code, output, _ = self.install("update", "libasound2t64")
        self.assertEqual(code, 1, output)
        self.assertRegex(output, "ERREUR.*ALSA")
        self.assertNotIn("reached-the-end", output)

    def test_goes_on_without_an_optional_package(self):
        for broken, other in (("ffmpeg", "python3"), ("python3", "ffmpeg")):
            with self.subTest(broken=broken):
                code, output, installed = self.install(broken)
                self.assertEqual(code, 0, output)
                self.assertEqual(set(installed), {"libasound2t64", other})
                self.assertRegex(output, f"ATTENTION.*{broken}")


@unittest.skipUnless(BASH, "bash is absent")
class SelfUpdateTest(unittest.TestCase):
    """`--system` brings the root helper of the self-update (#984)."""

    HELPER = "install -D -m 755 tmp/auris-self-install /usr/local/sbin/auris-self-install"
    RULE = "install -D -m 440 tmp/auris-self-install.sudoers /etc/sudoers.d/auris-self-install"

    def install(self, mode="system", checkout=False, **fakes):
        tools = {
            "mktemp": "echo tmp",
            "dirname": "echo .",
            "stat": "echo 1000",
            **{name: f'echo "{name} $*" >> calls' for name in ("rm", "cp", "curl", "visudo", "install")},
            **fakes,
        }
        part = block("# --- Self-update from the web page .*", r"\$SYSTEMCTL daemon-reload")
        # The folder is there in both cases: a piped script must not read it.
        body = f"MODE={mode}\n/usr/bin/mkdir -p packaging\n"
        body += "for f in auris-self-install auris-self-install.sudoers; do : > packaging/$f; done\n"
        if checkout:
            part = f"/usr/bin/cat > install.sh <<'END'\n{part}\nEND\n. ./install.sh\n"
        return run_block(body + part, tools)

    def test_piped_it_downloads_both_files_from_the_main_branch(self):
        code, output, calls = self.install()
        self.assertEqual(code, 0, output)
        main = "https://raw.githubusercontent.com/mjcc30/auris/main/packaging/auris-self-install"
        self.assertEqual([c.split()[-1] for c in calls if c.startswith("curl ")], [main, f"{main}.sudoers"])
        self.assertFalse([c for c in calls if c.startswith("cp ")])
        self.assertLess(calls.index("visudo -cqf tmp/auris-self-install.sudoers"), calls.index(self.RULE))
        self.assertIn(self.HELPER, calls)
        self.assertNotIn("ATTENTION", output)

    def test_a_checkout_uses_its_own_files(self):
        code, output, calls = self.install(checkout=True)
        self.assertEqual(code, 0, output)
        self.assertFalse([c for c in calls if c.startswith("curl ")])
        self.assertIn("cp ./packaging/auris-self-install tmp/auris-self-install", calls)
        self.assertIn(self.HELPER, calls)
        self.assertIn(self.RULE, calls)

    def test_a_folder_of_another_owner_is_not_used(self):
        """In /tmp, another user can put a `packaging` next to the script."""
        other = 'case "$*" in "-c %u ./packaging") echo 1001 ;; "-c %u ./install.sh") echo 0 ;; *) exit 1 ;; esac'
        for name, stat in (("another owner", other), ("owners unknown", "exit 1")):
            with self.subTest(name):
                code, output, calls = self.install(checkout=True, stat=stat)
                self.assertEqual(code, 0, output)
                self.assertEqual(len([c for c in calls if c.startswith("curl ")]), 2)
                self.assertFalse([c for c in calls if c.startswith("cp ")])
                self.assertIn(self.RULE, calls)

    def test_a_failure_is_only_a_warning(self):
        for broken in ("curl", "visudo", "install"):
            with self.subTest(broken=broken):
                code, output, calls = self.install(**{broken: "exit 1"})
                self.assertEqual(code, 0, output)
                self.assertIn("reached-the-end", output)
                self.assertRegex(output, "ATTENTION.*relancez ce script")
                self.assertNotIn(self.RULE, calls)

    def test_a_user_install_needs_none_of_it(self):
        code, output, calls = self.install(mode="user")
        self.assertEqual((code, calls), (0, []), output)


if __name__ == "__main__":
    unittest.main()
