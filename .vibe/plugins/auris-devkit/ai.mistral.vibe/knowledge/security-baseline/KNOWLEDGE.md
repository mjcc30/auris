---
name: security-baseline
description: Security baseline for any repo versioned with an AI agent: no secrets in git (even encrypted), anti-leak pre-commit/pre-push hooks, secrets outside the repo, procedure in case of a leak. Complemented by the vibe-security plugin (review method: sources, sinks, authz…).
display_name: Security baseline
icon: shield
---

# Security baseline

## Absolute rule

**No secret in git, even encrypted.** Git history is eternal: a later clone
would recover the data if the encryption breaks. Secrets live outside the repo:

- environment variables / `~/.vibe/.env` (never read or displayed by the agent);
- GitHub Secrets / CI/CD secrets;
- external manager (SOPS + KMS, Vault…), never the repo.

## Layered defenses

1. **Local git hooks** (`.githooks/`, enabled via
   `git config core.hooksPath .githooks`): pre-commit blocks secret patterns
   (token prefixes like glpat/ghp/gho/github_pat, private keys,
   AKIA…, `token = …`), sensitive file names, build artifacts,
   files > 5 MB; commit-msg enforces the conventional commit; pre-push
   rescans.
2. **Blocking CI**: semgrep (secrets), CodeQL, dependency audit
   (cargo audit/deny, npm audit), commit lint (cocogitto).
3. **Project memory** (`.vibe/memory/`): gitignored, never pushed, off-repo
   backup — a PAT never goes in there.
4. **vibe-security plugin** (enabled user-side): security review method
   knowledge (sources/sinks/authz/inventory) to consult before any PR
   touching auth, user data or secrets.

## If a secret leaks into the repo

1. **Revoke immediately** the secret at the issuer (rotation), do not
   wait for the cleanup.
2. Purge the history (BFG / git filter-repo), force-push, invalidate clones.
3. Notify everyone who cloned the repo.
4. Add a hook/CI rule that should have caught the leak; open a
   post-mortem issue.

## Prohibitions

- Never read/display `.env` or `~/.vibe/.env`.
- Never commit a token, key, certificate, database dump containing
  personal data.
- Never push a branch containing a secret "to fix later".
