# ADR-0001 — Monorepo, single Cargo workspace

- Status: accepted
- Date: 2026-11-24

## Context

A single distributable binary, but clean, testable code per component.
One repo per component or a monorepo?

## Decision

Monorepo `mjcc30/auris`, Cargo workspace (`crates/*` + `ui/`), a single
`auris` binary as output. GitHub releases serve the binaries per target.

## Consequences

- + simple releases (one tag = one binary per platform)
- + single CI, global coverage, easy cross-crate refactorings
- + UI embedded in the binary (rust-embed on `ui/dist`)
- − bigger repository ; mitigated by `.gitignore` (target/, node_modules/)
