---
name: auris-projections
description: Use the Auris code maps (projections) to find where a change lands before coding, and to check in review that a branch changes the structure only as intended (sources, REST routes and TS exports, crate dependencies, CI jobs). CLI first, so it works on every backend; the projections MCP tools are a bonus where present.
---

# auris-projections — the code maps of Auris

A projection is a map extracted from the code: entities and their links, no
code lines. The definitions live in `.github/projections/<id>/`. Today:

| id | what it maps | look at it when the task touches |
|---|---|---|
| `auris-sources` | each music source kind and the modules it uses | `crates/auris-sources`, a new or changed source |
| `auris-api-surface` | REST routes and the UI's TypeScript exports | `crates/auris-web` routes, `ui/src` exports |
| `auris-cargo-workspace` | crates and their dependencies | a `Cargo.toml`, the crate layering rules of AGENTS.md |
| `github-actions-jobs-ci` | jobs of the CI workflow | `.github/workflows/ci.yml` |

`projections` is on the PATH. Always pass `--trust` (the definitions run code
from this repository). Every command prints text; add `--json` for a document.

## Before coding: where does it land?

```bash
projections list                                   # the projections defined here
projections show -p auris-sources --trust          # the map of the working tree
```

Cite the entities you will touch in your plan (for example `source:Archive`
uses `module:http`). Read code only after the map told you where.

## Before the PR and in review: what did the branch change?

```bash
projections compare origin/main...HEAD --all --trust
projections check -p <id> --trust --no-render      # each id: AGENTS.md requires it
```

Every change a comparison reports must be intended by the task: a new route,
a new crate dependency or a removed CI job that the issue does not ask for is
a finding. Write the changed maps in the PR body ("Cartes projections :
aucune" when none changed). CI posts the same comparison as one PR comment
only when a map changed; no comment means no map changed.

## For the person

`projections view show -p <id> --trust --open` opens the map in a browser
page on this machine, and `projections compare origin/main...HEAD -p <id> --trust --html change.html`
writes one file to share. Offer it; do not open pages on an unattended task.

## When it fails

- Extraction fails in a worktree because git cannot write: report it and go
  on with the other checks; never work around it in the main checkout.
- `doctor` lists what a projection needs: `projections doctor`.
- A map that is wrong or missing something is a bug in its extractor under
  `.github/projections/<id>/`: open an issue rather than ignoring it.
