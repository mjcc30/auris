## What?

<!-- One-sentence summary, written in English. The PR title must be a
     conventional commit in English, with a short imperative subject:
     feat(scope): short imperative subject
     fix(scope): short imperative subject -->

Closes #

## Type of change

- [ ] `feat` feature
- [ ] `fix` bug
- [ ] `docs` documentation
- [ ] `refactor` / `perf` / `test` / `ci` / `chore` / `style` / `build`

## How to test?

<!-- Commands / manual verification steps -->

```bash
cargo test
```

## Checklist

- [ ] `cargo fmt --check` passes
- [ ] `cargo clippy --all-targets -- -D warnings` passes
- [ ] `cargo test` passes (TDD: tests added with the code)
- [ ] Refactoring: dedicated `refactor/<scope>` branch + non-regression tests (unit + `npm run test:e2e` on the UI side) green before/after
- [ ] Coverage not degraded (`cargo llvm-cov`, `npm run test:coverage` on the UI side — thresholds enforced in CI)
- [ ] `cog check` passes (conventional commits)
- [ ] Docs updated if needed (docs/, README)
- [ ] Kanban ticket moved to `status/review`
