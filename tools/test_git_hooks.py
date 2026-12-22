#!/usr/bin/env python3
"""The checks of .githooks/pre-commit and pre-push: the secrets scan (#914, #924), the file
names and sizes (#922), and that they fail closed (#912).

Each test runs the real hook through git (commit or push) in a throwaway
repository: a secret is refused, a clean change is accepted, and a scan that
cannot run refuses the operation instead of letting it through.

Run: python3 -m unittest discover -s tools -p 'test_*.py' -v
"""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Matches the AWS key pattern, never a real key. Split so that this file does
# not trip the hooks itself.
FAKE_SECRET = "AKIA" + "EXAMPLE" * 2 + "AA"

LATIN1_SECRET_LINE = f"cl\xe9 {FAKE_SECRET}\n".encode("latin-1")
FAKE_VALUE = "abcdefghij" + "0123456789"

# One line per alternative of the patterns, all obviously fake.
TOKENS = {
    "gitlab": "glpat-" + "a" * 20,
    "github classic": "ghp_" + "a" * 30,
    "github oauth": "gho_" + "a" * 30,
    "github fine-grained": "github_pat_" + "a" * 30,
    "aws": FAKE_SECRET,
    "private key": "-----BEGIN RSA " + "PRIVATE KEY-----",
    "10/8 address": "10." + "1.2.3",
    "172.16/12 address": "172." + "16.2.3",
    "192.168/16 address": "192." + "168.2.3",
    "link-local address": "169." + "254.2.3",
    "home folder": "/home/" + "someone/",
}
# The generic pattern, in pre-commit only.
CREDENTIALS = {
    "assignment": f'password = "{FAKE_VALUE}"',
    "upper case yaml": f"PASSWORD: {FAKE_VALUE}",
    "env file": f"api_key={FAKE_VALUE}",
    "mixed case": f"let apiKey = '{FAKE_VALUE}';",
    "json": f'{{"access_token": "{FAKE_VALUE}"}}',
    "tab before the value": f"secret:\t{FAKE_VALUE}",
    "query string": f'"http://localhost/api/state?access_token={FAKE_VALUE}"',
    "shell argument": f"run -e TOKEN={FAKE_VALUE} image",
}
ORDINARY_CODE = """\
token: String,
token: CancellationToken,
let token = generate_session_token();
let password = settings.remote_access_password.clone();
password: password_from_the_request,
const secret = readSecretFromTheKeyring(name);
"password": "short"
auris ALL=(root) NOPASSWD: /usr/bin/systemctl reboot
token_file = "/run/secrets/auris/token"
secret: /run/secrets/auris/token
akiaexampleexampleaa is not an upper case key
"""

# Stand-ins for grep, first on the PATH: all calls fail, or only the call that
# looks for the patterns, known by its options, as a crash would.
BROKEN_GREP = "#!/bin/sh\nexit 2\n"
BROKEN_PATTERN_GREP = '#!/bin/sh\nif [ "$1" = "-anE" ]; then exit 2; fi\nPATH="${PATH#*:}" exec grep "$@"\n'
BROKEN_CREDENTIAL_GREP = BROKEN_PATTERN_GREP.replace("-anE", "-aniE")
BROKEN_NAME_GREP = '#!/bin/sh\ncase "$*" in *id_rsa*) exit 2 ;; esac\nPATH="${PATH#*:}" exec grep "$@"\n'
# A stand-in for git that runs ACTION for the calls whose arguments contain OPTION.
FAKE_GIT = '#!/bin/sh\ncase " $* " in *" OPTION "*) ACTION ;; esac\nPATH="${PATH#*:}" exec git "$@"\n'

SIZE_LIMIT = 5 * 1024 * 1024
# Few lines and exactly the limit: the size counts, not the number of lines (#922).
BINARY_AT_LIMIT = bytes(range(256)) * (SIZE_LIMIT // 256)
TEXT_AT_LIMIT = (b"x" * 1023 + b"\n") * (SIZE_LIMIT // 1024)


class HookCase(unittest.TestCase):
    hook = ""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.repo = self.tmp / "repo"
        self.repo.mkdir()
        hooks = self.tmp / "hooks"
        hooks.mkdir()
        shutil.copy(ROOT / ".githooks" / self.hook, hooks / self.hook)
        (hooks / self.hook).chmod(0o755)
        (self.tmp / "gitconfig").write_text(
            "[user]\n\tname = Test\n\temail = test@example.com\n[init]\n\tdefaultBranch = main\n"
            "[core]\n\tautocrlf = false\n\tprotectNTFS = false\n",
            encoding="utf-8",
        )
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        self.env["GIT_CONFIG_GLOBAL"] = str(self.tmp / "gitconfig")
        self.env["GIT_CONFIG_NOSYSTEM"] = "1"
        # In a UTF-8 locale grep calls a line with a latin-1 byte binary (#914).
        self.env["LC_ALL"] = "C.UTF-8"
        self.git("init", "-q")
        self.commit_file("README", "hello\n")
        self.git("config", "core.hooksPath", hooks.as_posix())

    def write(self, name, content):
        data = content if isinstance(content, bytes) else content.encode("utf-8")
        (self.repo / name).write_bytes(data)

    def git(self, *args, check=True):
        out = subprocess.run(
            ["git", *args], cwd=self.repo, env=self.env, capture_output=True, text=True, encoding="utf-8", errors="replace"
        )
        if check and out.returncode != 0:
            self.fail(f"git {' '.join(args)}: {out.stdout}{out.stderr}")
        return out

    def commit_file(self, name, content):
        self.write(name, content)
        self.git("add", name)
        self.git("commit", "-q", "--no-verify", "-m", "test: setup")

    def break_temp_folder(self):
        # Git Bash mounts /tmp from TMP/TEMP, but shares the mount between running
        # processes: /tmp itself is missing only when no other Git Bash is alive.
        # test_hook_writes_no_temp_file covers /tmp on every machine.
        for name in ("TMPDIR", "TMP", "TEMP"):
            self.env[name] = str(self.tmp / "missing")

    def stage(self, name, content="x\n", mode="100644"):
        # Straight into the index: Windows cannot create every name, nor a symlink.
        if mode == "160000":
            blob = "1" * 40
        else:
            source = self.tmp / "blob"
            source.write_bytes(content if isinstance(content, bytes) else content.encode("utf-8"))
            blob = self.git("hash-object", "-w", "--no-filters", source.as_posix()).stdout.strip()
        self.git("update-index", "--add", "--cacheinfo", f"{mode},{blob},{name}")

    def break_git(self, option, action="exit 3"):
        self.replace_tool("git", FAKE_GIT.replace("OPTION", option).replace("ACTION", action))

    def replace_grep(self, script):
        self.replace_tool("grep", script)

    def replace_tool(self, name, script):
        fake = self.tmp / "bin"
        fake.mkdir(exist_ok=True)
        (fake / name).write_text(script, encoding="utf-8", newline="\n")
        (fake / name).chmod(0o755)
        # git puts its own folders first on the PATH: prepend from BASH_ENV,
        # which bash reads before the hook.
        rc = self.tmp / "bash_env"
        rc.write_text(f'PATH="$(cd "{fake.as_posix()}" && pwd):$PATH"\n', encoding="utf-8", newline="\n")
        self.env["BASH_ENV"] = rc.as_posix()

    def assert_accepted(self, out):
        self.assertEqual(out.returncode, 0, out.stdout + out.stderr)

    def assert_refused(self, out, message):
        self.assertNotEqual(out.returncode, 0, "the hook let it through")
        self.assertIn(message, out.stderr)

    def add_script(self, name, output):
        path = self.tmp / name
        path.write_text(f"#!/bin/sh\necho {output}\n", encoding="utf-8", newline="\n")
        path.chmod(0o755)
        return path.as_posix()

    def set_diff_driver(self, key, value):
        self.commit_file(".gitattributes", "*.txt diff=custom\n")
        self.git("config", f"diff.custom.{key}", value)

    def test_hook_writes_no_temp_file(self):
        # The only check of the /tmp cause that also works where /tmp is writable.
        text = (ROOT / ".githooks" / self.hook).read_text(encoding="utf-8")
        code = [line for line in text.splitlines() if not line.lstrip().startswith("#")]
        self.assertEqual([line for line in code if "/tmp" in line or "mktemp" in line or "<<" in line], [])


class PreCommitTest(HookCase):
    hook = "pre-commit"

    def commit(self, content):
        self.write("config.txt", content)
        self.git("add", "config.txt")
        return self.git("commit", "-m", "test: change", check=False)

    def test_secret_refused(self):
        self.assert_refused(self.commit(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_clean_change_accepted(self):
        self.assert_accepted(self.commit("nothing to hide\n"))

    def test_secret_on_a_latin1_line_refused(self):
        self.assert_refused(self.commit(LATIN1_SECRET_LINE), "secret potentiel")

    def test_latin1_line_without_secret_accepted(self):
        self.assert_accepted(self.commit("d\xe9j\xe0 vu\n".encode("latin-1")))

    def test_each_token_type_refused(self):
        for name, line in {**TOKENS, **CREDENTIALS}.items():
            with self.subTest(name):
                self.assert_refused(self.commit(line + "\n"), "secret potentiel")

    def test_ordinary_code_accepted(self):
        self.assert_accepted(self.commit(ORDINARY_CODE))

    # The user's git settings must not change the text that is scanned (#921).
    def test_secret_refused_with_forced_colours(self):
        for key in ("color.ui", "color.diff"):
            with self.subTest(key):
                self.git("config", key, "always")
                self.assert_refused(self.commit(f"key {FAKE_SECRET}\n"), "secret potentiel")
                self.git("config", "--unset", key)

    def test_secret_refused_with_external_diff_config(self):
        self.git("config", "diff.external", self.add_script("external", "replaced"))
        self.assert_refused(self.commit(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_refused_with_external_diff_variable(self):
        self.env["GIT_EXTERNAL_DIFF"] = self.add_script("external", "replaced")
        self.assert_refused(self.commit(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_refused_with_diff_driver_command(self):
        self.set_diff_driver("command", self.add_script("external", "replaced"))
        self.assert_refused(self.commit(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_refused_with_textconv(self):
        self.set_diff_driver("textconv", self.add_script("textconv", "converted"))
        self.assert_refused(self.commit(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_refused_in_a_file_marked_binary(self):
        self.commit_file(".gitattributes", "*.txt -diff\n")
        self.assert_refused(self.commit(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_refused_with_a_binary_diff_driver(self):
        self.set_diff_driver("binary", "true")
        self.assert_refused(self.commit(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_refused_above_the_big_file_threshold(self):
        self.git("config", "core.bigFileThreshold", "5")
        self.assert_refused(self.commit(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_in_a_utf16_file_refused(self):
        for encoding in ("utf-16-le", "utf-16-be"):
            with self.subTest(encoding):
                text = f"\ufeffhello\nkey {FAKE_SECRET}\n"
                self.assert_refused(self.commit(text.encode(encoding)), "secret potentiel")
                self.git("reset", "-q", "--hard", "main")

    def test_binary_file_without_secret_accepted(self):
        out = self.commit(bytes(range(256)) * 64)
        self.assert_accepted(out)
        self.assertNotIn("null byte", out.stderr)

    def test_commit_without_added_line_accepted(self):
        self.git("rm", "-q", "README")
        self.assert_accepted(self.git("commit", "-m", "test: remove", check=False))

    def test_secret_refused_without_temp_folder(self):
        self.break_temp_folder()
        self.assert_refused(self.commit(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_clean_change_accepted_without_temp_folder(self):
        self.break_temp_folder()
        self.assert_accepted(self.commit("nothing to hide\n"))

    def test_broken_grep_refused(self):
        self.replace_grep(BROKEN_GREP)
        self.assert_refused(self.commit("nothing to hide\n"), "secrets scan could not run")

    def test_broken_pattern_scan_refused(self):
        self.replace_grep(BROKEN_PATTERN_GREP)
        self.assert_refused(self.commit("nothing to hide\n"), "secrets scan could not run")

    def test_broken_credential_scan_refused(self):
        self.replace_grep(BROKEN_CREDENTIAL_GREP)
        self.assert_refused(self.commit("nothing to hide\n"), "secrets scan could not run")

    def test_unreadable_diff_refused(self):
        (self.repo / "config.txt").write_text("nothing to hide\n", encoding="utf-8")
        self.git("add", "config.txt")
        blob = self.git("rev-parse", ":config.txt").stdout.strip()
        path = self.repo / ".git" / "objects" / blob[:2] / blob[2:]
        path.chmod(0o644)
        path.unlink()
        (self.repo / "config.txt").unlink()  # git diff would read the same content from it
        self.assert_refused(self.git("commit", "-m", "test: change", check=False), "secrets scan could not run")

    def commit_staged(self):
        return self.git("commit", "-m", "test: change", check=False)

    def assert_staged_refused(self, name, message, content="x\n"):
        self.stage(name, content)
        self.assert_refused(self.commit_staged(), message)
        self.git("reset", "-q")

    # git quotes an unusual name, which hid it from the name checks (#922).
    def test_forbidden_name_refused(self):
        for name in ("cle.pem", "cl\xe9.pem", "my key.pem", 'a"b.pem', "sub dir/it's.key", "tab\there.pem"):
            with self.subTest(name):
                self.assert_staged_refused(name, "fichier sensible")

    def test_built_asset_refused(self):
        for name in ("app.js", "\xe9t\xe9.js", "my app.js", 'a"b.js'):
            with self.subTest(name):
                self.assert_staged_refused(f"ui/dist/assets/{name}", "ui/dist/assets/ est stag")

    def test_unusual_harmless_name_accepted(self):
        for name in ("cl\xe9.txt", "my key.pem.md", 'a"b.txt', "docs/ui/dist/assets/\xe9.js"):
            self.stage(name)
        self.assert_accepted(self.commit_staged())

    # The limit is in bytes of the staged blob, not in lines (#922).
    def test_file_over_the_size_limit_refused(self):
        for name, content in {"big.bin": BINARY_AT_LIMIT, "big.txt": TEXT_AT_LIMIT, "gros \xe9t\xe9.txt": TEXT_AT_LIMIT}.items():
            with self.subTest(name):
                self.assert_staged_refused(name, "fichier > 5 Mo", content + b"x")

    def test_file_at_the_size_limit_accepted(self):
        self.stage("big.bin", BINARY_AT_LIMIT)
        self.stage("big.txt", TEXT_AT_LIMIT)
        self.assert_accepted(self.commit_staged())

    def test_renamed_file_over_the_size_limit_refused(self):
        self.commit_file("big.txt", TEXT_AT_LIMIT + b"x")
        self.git("mv", "big.txt", "moved.txt")
        self.assert_refused(self.commit_staged(), "fichier > 5 Mo")

    def test_submodule_accepted(self):
        self.stage("module", mode="160000")
        self.assert_accepted(self.commit_staged())

    # A tracked symlink replaced by a regular file has the status T (#924).
    def replace_symlink(self, name, content):
        self.stage(name, "target", mode="120000")
        self.git("commit", "-q", "--no-verify", "-m", "test: setup")
        self.stage(name, content)
        self.assertEqual(self.git("diff", "--cached", "--name-status").stdout.split()[0], "T")
        return self.commit_staged()

    def test_secret_in_a_file_replacing_a_symlink_refused(self):
        self.assert_refused(self.replace_symlink("link", f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_forbidden_name_replacing_a_symlink_refused(self):
        self.assert_refused(self.replace_symlink("cle.pem", "x\n"), "fichier sensible")

    def test_big_file_replacing_a_symlink_refused(self):
        self.assert_refused(self.replace_symlink("link", TEXT_AT_LIMIT + b"x"), "fichier > 5 Mo")

    def test_clean_file_replacing_a_symlink_accepted(self):
        self.assert_accepted(self.replace_symlink("link", "nothing to hide\n"))

    def test_broken_file_checks_refused(self):
        for option, action in (
            ("--name-only", "exit 3"),
            ("--raw", "exit 3"),
            ("cat-file", "exit 3"),
            ("cat-file", "cat > /dev/null; echo 1234 missing; exit 0"),
        ):
            with self.subTest(option, action=action):
                self.break_git(option, action)
                self.assert_refused(self.commit("nothing to hide\n"), "could not run")

    def test_broken_name_scan_refused(self):
        self.replace_grep(BROKEN_NAME_GREP)
        self.assert_refused(self.commit("nothing to hide\n"), "could not run")


class PrePushTest(HookCase):
    hook = "pre-push"

    def setUp(self):
        super().setUp()
        self.git("init", "-q", "--bare", (self.tmp / "remote").as_posix())
        self.git("remote", "add", "origin", (self.tmp / "remote").as_posix())
        self.git("push", "-q", "--no-verify", "origin", "main")
        self.git("checkout", "-q", "-b", "topic")

    def push(self, text):
        self.commit_file("config.txt", text)
        return self.git("push", "origin", "topic", check=False)

    def test_secret_refused(self):
        self.assert_refused(self.push(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_clean_push_accepted(self):
        self.assert_accepted(self.push("nothing to hide\n"))

    def test_secret_on_a_latin1_line_refused(self):
        self.assert_refused(self.push(LATIN1_SECRET_LINE), "secret potentiel")

    def test_latin1_line_without_secret_accepted(self):
        self.assert_accepted(self.push("d\xe9j\xe0 vu\n".encode("latin-1")))

    def test_each_token_type_refused(self):
        for name, line in TOKENS.items():
            with self.subTest(name):
                self.assert_refused(self.push(line + "\n"), "secret potentiel")
                self.git("reset", "-q", "--hard", "main")

    # The user's git settings must not change the text that is scanned (#921).
    def test_secret_refused_with_forced_colours(self):
        self.git("config", "color.ui", "always")
        self.assert_refused(self.push(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_refused_with_textconv(self):
        self.set_diff_driver("textconv", self.add_script("textconv", "converted"))
        self.assert_refused(self.push(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_refused_in_a_file_marked_binary(self):
        self.commit_file(".gitattributes", "*.txt -diff\n")
        self.assert_refused(self.push(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_refused_with_a_binary_diff_driver(self):
        self.set_diff_driver("binary", "true")
        self.assert_refused(self.push(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_refused_above_the_big_file_threshold(self):
        self.git("config", "core.bigFileThreshold", "5")
        self.assert_refused(self.push(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_in_a_utf16_file_refused(self):
        for encoding in ("utf-16-le", "utf-16-be"):
            with self.subTest(encoding):
                text = f"\ufeffhello\nkey {FAKE_SECRET}\n"
                self.assert_refused(self.push(text.encode(encoding)), "secret potentiel")
                self.git("reset", "-q", "--hard", "main")

    def test_binary_file_without_secret_accepted(self):
        out = self.push(bytes(range(256)) * 64)
        self.assert_accepted(out)
        self.assertNotIn("null byte", out.stderr)

    def test_push_without_new_commit_accepted(self):
        self.assert_accepted(self.git("push", "origin", "topic", check=False))

    def test_secret_refused_without_temp_folder(self):
        self.break_temp_folder()
        self.assert_refused(self.push(f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_broken_grep_refused(self):
        self.replace_grep(BROKEN_GREP)
        self.assert_refused(self.push("nothing to hide\n"), "secrets scan could not run")

    def test_broken_pattern_scan_refused(self):
        self.replace_grep(BROKEN_PATTERN_GREP)
        self.assert_refused(self.push("nothing to hide\n"), "secrets scan could not run")

    def test_unreadable_history_refused(self):
        self.commit_file("config.txt", "nothing to hide\n")
        blob = self.git("rev-parse", "HEAD:config.txt").stdout.strip()
        path = self.repo / ".git" / "objects" / blob[:2] / blob[2:]
        path.chmod(0o644)
        path.unlink()
        (self.repo / "config.txt").unlink()  # git log could read the same content from it
        self.assert_refused(self.git("push", "origin", "topic", check=False), "secrets scan could not run")

    # A merge of main into the topic branch: only the lines of the resolution
    # itself are new (#924).
    def merge_main(self, resolution, main="main\n", topic="topic\n", name="config.txt"):
        self.commit_file(name, topic)
        self.git("checkout", "-q", "main")
        self.commit_file(name, main)
        self.git("push", "-q", "--no-verify", "origin", "main")
        self.git("checkout", "-q", "topic")
        self.assertNotEqual(self.git("merge", "main", check=False).returncode, 0, "no conflict to resolve")
        self.commit_file(name, resolution)
        self.assertEqual(len(self.git("log", "-1", "--format=%p").stdout.split()), 2)
        return self.git("push", "origin", "topic", check=False)

    def test_secret_added_in_a_merge_resolution_refused(self):
        self.assert_refused(self.merge_main(f"topic\nmain\nkey {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_in_a_merge_resolution_marked_binary_refused(self):
        self.commit_file(".gitattributes", "*.txt -diff\n")
        self.assert_refused(self.merge_main(f"topic\nmain\nkey {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_in_a_utf16_merge_resolution_refused(self):
        out = self.merge_main(
            f"\ufefftopic\nkey {FAKE_SECRET}\n".encode("utf-16-le"),
            main="\ufeffmain\n".encode("utf-16-le"),
            topic="\ufefftopic\n".encode("utf-16-le"),
        )
        self.assert_refused(out, "secret potentiel")

    def test_secret_from_the_topic_kept_by_a_merge_refused(self):
        secret = f"key {FAKE_SECRET}\n"
        self.assert_refused(self.merge_main("main\n" + secret, topic=secret), "secret potentiel")

    def test_clean_merge_resolution_accepted(self):
        self.assert_accepted(self.merge_main("topic\nmain\nboth\n"))

    def test_line_of_main_kept_by_a_merge_accepted(self):
        secret = f"key {FAKE_SECRET}\n"
        self.assert_accepted(self.merge_main("topic\n" + secret, main=secret))

    def test_line_of_main_next_to_a_change_accepted(self):
        # A context line that starts with + is not an added line.
        self.git("checkout", "-q", "main")
        self.commit_file("sample.diff", f"+key {FAKE_SECRET}\nend\n")
        self.git("push", "-q", "--no-verify", "origin", "main")
        self.git("checkout", "-q", "topic")
        self.git("merge", "-q", "main")
        self.commit_file("sample.diff", f"+key {FAKE_SECRET}\nchanged\n")
        self.assert_accepted(self.git("push", "origin", "topic", check=False))

    def merge_branches(self, *names, extra):
        # Merges without conflict, with a file that no parent has.
        for name in names:
            self.git("checkout", "-q", "-b", name, "main")
            self.commit_file(name, name + "\n")
        self.git("checkout", "-q", "topic")
        self.commit_file("topic", "topic\n")
        self.git("merge", "-q", "--no-commit", *names)
        self.commit_file("extra", extra)
        self.assertEqual(len(self.git("log", "-1", "--format=%p").stdout.split()), len(names) + 1)
        return self.git("push", "origin", "topic", check=False)

    def test_secret_added_in_a_merge_without_conflict_refused(self):
        self.assert_refused(self.merge_branches("one", extra=f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_secret_added_in_an_octopus_merge_refused(self):
        self.assert_refused(self.merge_branches("one", "two", extra=f"key {FAKE_SECRET}\n"), "secret potentiel")

    def test_clean_octopus_merge_accepted(self):
        self.assert_accepted(self.merge_branches("one", "two", extra="nothing to hide\n"))

    def test_unreadable_merge_resolution_refused(self):
        self.merge_main("topic\nmain\nboth\n")
        self.git("push", "-q", "--no-verify", "origin", ":topic")
        blob = self.git("rev-parse", "HEAD:config.txt").stdout.strip()
        path = self.repo / ".git" / "objects" / blob[:2] / blob[2:]
        path.chmod(0o644)
        path.unlink()
        (self.repo / "config.txt").unlink()
        self.assert_refused(self.git("push", "origin", "topic", check=False), "secrets scan could not run")

    def test_broken_octopus_scan_refused(self):
        self.break_git("--min-parents=3")
        self.assert_refused(self.push("nothing to hide\n"), "secrets scan could not run")

    # The tracked names are read like in pre-commit (#922).
    def test_forbidden_tracked_name_refused(self):
        for name in ("cle.pem", "cl\xe9.pem", 'a"b.pem', "my key.pem"):
            with self.subTest(name):
                self.stage(name)
                self.git("commit", "-q", "--no-verify", "-m", "test: setup")
                self.assert_refused(self.git("push", "origin", "topic", check=False), "fichier sensible")
                self.git("reset", "-q", "--hard", "main")

    def test_broken_tracked_names_refused(self):
        self.break_git("ls-files")
        self.assert_refused(self.push("nothing to hide\n"), "could not run")


del HookCase  # abstract: unittest would collect it and run it without a hook


if __name__ == "__main__":
    unittest.main()
