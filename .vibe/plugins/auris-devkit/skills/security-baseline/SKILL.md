---
name: security-baseline
description: Load this skill before touching auth, secrets, user data, or git history in any repo: absolute rule of no secrets in git (even encrypted), where secrets live instead, the pre-commit/pre-push hooks and CI jobs that enforce it, and the incident runbook if a secret leaks (revoke first, then purge history).
---

# Security baseline

## Absolute rule

**No secret in git, even encrypted.** History is eternal: a clone would
recover the data if the encryption breaks. Never a token, private key,
certificate, `.env`, personal-data dump in a commit — even "to fix later".

## Where secrets live

- Environment variables; `~/.vibe/.env` (never read/displayed by the agent).
- CI/CD secrets (GitHub Secrets…).
- External manager (SOPS + KMS, Vault…) — outside the repo.
- Local dev tokens: file outside the repo or `/tmp`, never committed.

## Defenses in place (do not disable)

- Git hooks `.githooks/` (`git config core.hooksPath .githooks`): pre-commit
  blocks secret patterns (token prefixes, private keys, AKIA…,
  `token = …`), sensitive file names, build artifacts, files > 5 MB;
  conventional commit-msg; pre-push rescan.
- Blocking CI: semgrep secrets, CodeQL, dependency audit, commit lint.
- `.vibe/memory/` gitignored + off-repo backup: no secret ever goes in there.
- `vibe-security` plugin: review method knowledge (sources, sinks,
  authz, inventory) — consult before any sensitive PR.

## Secret-leak runbook

1. **Revoke/rotate immediately** at the issuer.
2. Purge the history (BFG / git filter-repo), force-push, invalidate clones.
3. Notify who cloned.
4. Add the missing rule (hook/CI) + post-mortem issue.

## Prohibitions

- Never read, display, edit or `cat` a `.env` / `~/.vibe/.env`.
- Never log a secret (log hooks mask them, do not try to bypass).
- Reading sensitive files outside the workdir = approval required.
