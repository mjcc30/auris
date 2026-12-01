# Governance & funding — Auris

How the Auris project is governed, funded and released. Guiding principle:
**the project must outlive its maintainer**. Inspired by principles.design —
"Principles for Independent Archives" (Luke Bacon), "37 Signals Principles",
"Principles of Ethical Web Development" (Adam Scott) — see
[DESIGN_PRINCIPLES.en.md](DESIGN_PRINCIPLES.en.md) (#213).

## Roles

| Role | Can | How to get there |
|---|---|---|
| Contributor | issues, PRs, discussions | from the first contribution |
| Regular contributor | PR review, co-writing docs | co-opted by a maintainer after several merged PRs |
| Maintainer | merge, triage, releases, signing keys | co-opted unanimously by sitting maintainers, recorded in an ADR |

## Bus factor and release keys

- Today: a single maintainer (mjcc30) holds the release keys.
- Target from **v1.0** onwards: at least **2 maintainers** holding the release
  keys (ghcr.io account, cosign/Sigstore keys, package store accounts), so the
  project keeps going if one of them is unavailable.
- Keys are never in the repository nor in a public CI.

## Decisions

- Structural decisions (architecture, licence, governance, funding): **ADR**
  in `adr/` — one ADR per decision, immutable (a new ADR supersedes the
  old one, past ADRs are never edited).
- Day-to-day decisions: public PR review.

## Release procedure

1. Green CI on `main` (17 check-runs; `cocogitto` and `dependency-review` are
   skipped on `main` pushes, that is normal).
2. `cog check` validates conventional commits.
3. Tag + changelog (cocogitto) + release notes.
4. Build packages (.deb/.rpm/Homebrew/winget/Inno Setup/Flatpak/Nix) and the
   Docker image `ghcr.io/mjcc30/auris`.
5. Sign artifacts with **cosign / Sigstore** (maintainer keys).
6. Publish: ghcr.io, package stores, disk images.

## Funding

- Official channels: **Ko-fi** and **Patreon** —
  [.github/FUNDING.yml](https://github.com/mjcc30/auris/blob/main/.github/FUNDING.yml).
- Public tiers (free local / supporter / insider / pro) and prices:
  [ROADMAP.md — v1.0 and beyond](ROADMAP.md).
- Commitment written in the
  [MANIFESTO](https://github.com/mjcc30/auris/blob/main/MANIFESTO.md)
  (principle 9): **no ads, no tracking, no dark patterns — including in paid
  versions**.

## Transparency

Issues, kanban board, ADRs and PRs are public. No product decision is made in
private. Code of conduct:
[CODE_OF_CONDUCT.md](https://github.com/mjcc30/auris/blob/main/CODE_OF_CONDUCT.md).
