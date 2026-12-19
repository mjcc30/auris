"""Git plumbing: history-free snapshots of a commit, patches, diffs, cleanup."""

import os
import shutil
import stat
import subprocess
import tarfile
import tempfile
import time
from pathlib import Path


def git(args, cwd, check=True, env=None, text=True):
    r = subprocess.run(
        ["git", *args], cwd=cwd, capture_output=True, text=text, env={**os.environ, **(env or {})}
    )
    if check and r.returncode != 0:
        err = r.stderr if text else r.stderr.decode("utf-8", "replace")
        raise RuntimeError(f"git {' '.join(args)}: {err.strip()}")
    return r


def commit_exists(repo, sha):
    return git(["cat-file", "-e", sha + "^{commit}"], repo, check=False).returncode == 0


def show_file(repo, sha, path):
    """Bytes of `path` at commit `sha` (the hidden tests come from here)."""
    return git(["show", f"{sha}:{path}"], repo, text=False).stdout


def patch_applies(repo, base, patch_path):
    """True if the patch applies on `base`; checked in a throwaway index, no checkout."""
    with tempfile.TemporaryDirectory() as tmp:
        env = {"GIT_INDEX_FILE": str(Path(tmp) / "index")}
        git(["read-tree", base], repo, env=env)
        r = git(["apply", "--cached", "--check", str(patch_path)], repo, check=False, env=env)
        return r.returncode == 0


def snapshot(repo, sha, dest, target_dir):
    """Export commit `sha` to `dest` as a fresh one-commit repository.

    The agent sees no history, so it cannot read the solution from `git log`.
    Cargo is pointed at `target_dir` (never inside the checkout) and that file
    stays out of every diff. Returns the snapshot commit.
    """
    dest = Path(dest)
    dest.mkdir(parents=True)
    tar = subprocess.Popen(["git", "archive", "--format=tar", sha], cwd=repo, stdout=subprocess.PIPE)
    with tarfile.open(fileobj=tar.stdout, mode="r|") as t:
        t.extractall(dest)
    if tar.wait() != 0:
        raise RuntimeError(f"git archive {sha} failed")
    (dest / ".cargo").mkdir(exist_ok=True)
    (dest / ".cargo" / "config.toml").write_text(
        f'[build]\ntarget-dir = "{Path(target_dir).as_posix()}"\n', encoding="utf-8"
    )
    git(["init", "-q"], dest)
    (dest / ".git" / "info" / "exclude").write_text(".cargo/config.toml\n", encoding="utf-8")
    return commit_all(dest, "base")


def commit_all(wt, message):
    ident = ["-c", "user.name=bench", "-c", "user.email=bench@localhost"]
    git(["add", "-A"], wt)
    git([*ident, "commit", "-q", "--allow-empty", "--no-verify", "-m", message], wt)
    return git(["rev-parse", "HEAD"], wt).stdout.strip()


def apply_patch(wt, patch_path):
    git(["apply", str(patch_path)], wt)
    return commit_all(wt, "candidate")


def diff_since(wt, base):
    """Everything the agent changed since `base`, new files included."""
    git(["add", "-A"], wt)
    return git(["diff", "--cached", base], wt).stdout


def rmtree(path, attempts=5, delay=1.0, sleep=time.sleep):
    """Delete a directory tree, read-only files included (Windows, .git objects).

    A folder still held by an agent process (WinError 32) is retried with a
    growing delay. Returns True when gone, False when it stays locked: never raises.
    """
    def onerror(func, p, _exc):
        os.chmod(p, stat.S_IWRITE)
        func(p)

    for i in range(attempts):
        if not Path(path).exists():
            return True
        try:
            shutil.rmtree(path, onerror=onerror)
        except OSError as e:
            print(f"warning: cannot delete {path} (attempt {i + 1}/{attempts}): {e}", flush=True)
            if i < attempts - 1:
                sleep(delay * (i + 1))
    return not Path(path).exists()
