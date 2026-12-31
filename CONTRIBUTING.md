# Contributing to Auris

Thank you for your interest. This project follows a strict but simple discipline —
it comes down to four rules: **conventional commits, TDD, coverage, review**.

## Reporting a bug (for users and contributors alike)

Open a [guided "Bug report" issue](https://github.com/mjcc30/auris/issues/new?template=bug_report.yml)
— or the **"Report a bug"** button in the app (Settings), which pre-fills
version, OS and audio output. See [docs/en/BUG_REPORTING.md](docs/en/BUG_REPORTING.md)
for what makes a report actionable: short reproduction steps, logs
(`AURIS_LOG=debug auris serve 2>&1 | tee auris.log`, or Settings → Logs in
the UI), version, OS, DAC, source and file format. **Always censor
credentials** (NAS passwords, tokens) in attached logs.
Security vulnerability: [SECURITY.md](SECURITY.md), never a public issue.

## 1. Setup

```bash
git clone https://github.com/<you>/auris.git && cd auris
cargo test            # everything must pass before you start
cargo install cocogitto cargo-llvm-cov   # local CI tools (optional)
```

## 2. Workflow

1. Pick a ticket on the [kanban](docs/en/BOARD.md) (labels `good first issue` / `help wanted` to get started).
2. Create a branch named `type/short-desc`: `feat/smb-playback`, `fix/dsd-seek`, `docs/api`...
   - **Refactoring = dedicated branch** `refactor/<scope>` (e.g. `refactor/ui-views`), never directly on `main`.
3. **TDD**: write the failing test first, then the code that makes it pass (red → green → refactor).
   - Any new logic in `auris-core`, `auris-sources`, `auris-player`, `auris-store`, `auris-library`, `auris-web`, `auris-updater` must land **with** its tests (`#[cfg(test)]` or `tests/`).
   - **Refactoring without regression**: extract the pure logic into a testable module, cover it with unit tests, then move the code; non-regression tests (unit + UI e2e) must pass **before and after** each commit. Reference examples: `crates/auris-player/src/queue.rs`, `crates/auris-web/src/util.rs`, `ui/src/player.ts`, `ui/src/queue.ts`.
   - `cargo test` must be green on your branch, no exceptions.
4. Open a PR to `main` (see `.github/PULL_REQUEST_TEMPLATE.md`).

## 3. Conventional commits (mandatory)

Language convention: **everything the project publishes is in English** — code,
identifiers, comments (CI job `comments-en` is a ratchet — new files must be
English-only, see #258), **commit messages, PR titles and bodies**, issues and
docs. UI strings go through i18n (fr/en). `docs/fr/` is kept as the French
documentation.

Format: `type(scope): subject` — subject in English, imperative, < 72 characters.
Pull request titles follow the same rule. The commit ends with the trailers of
the agent that wrote it (e.g. `Co-Authored-By: Claude <noreply@anthropic.com>`),
checked by `cog check`.

| Type | Usage |
|---|---|
| `feat` | new feature |
| `fix` | bug fix |
| `docs` | documentation only |
| `style` | formatting (rustfmt) with no logic change |
| `refactor` | refactoring with no behavior change |
| `perf` | performance improvement |
| `test` | test-only additions/changes |
| `build` | dependencies, build, CI |
| `ci` | GitHub workflows |
| `chore` | miscellaneous |
| `revert` | revert a commit |

Examples: `feat(player): decode DFF to DoP`, `fix(web): return 404 on /api/cover/{id}`.

CI checks every commit in the PR with **cocogitto** (`cog check`). A non-compliant commit blocks the merge. Locally: `cog check`, `cog bump --auto` for versions.

## 4. Quality & coverage

- `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` must pass (CI).
- **Coverage**: `cargo llvm-cov --lcov --output-path lcov.info`; minimum **60 %**
  on non-UI crates, target 80 % on `auris-core`. CI publishes the report as an
  artifact, comments on the PR, and **fails the job below the threshold** (`--fail-under-lines`).
- **Mutation testing** (refactor safety net, #258): `cargo mutants` runs in CI
  (workflow `mutants.yml`) on the crates changed by the PR, plus a full sharded
  run every week. The score ratchet `tools/mutants-ratchet.py` fails the job when
  a package's mutation score drops below the committed baseline
  `tools/mutants-baseline.json`. Locally: `cargo mutants -p auris-core --no-times`;
  after an accepted run, refresh the baseline with
  `python3 tools/mutants-ratchet.py --out mutants.out --write`. Config: `.cargo/mutants.toml`.
- UI (`ui/`): Vitest tests for state logic (player, WebSocket); `npm test`.
  UI coverage with threshold in CI: `npm run test:coverage` (vitest, v8 provider).
- **E2e tests (BDD)**: `ui/e2e/*.spec.ts` written as `test.step("Given … / When … / Then …")`
  Playwright, in French — readable without a `.feature` toolchain. Cucumber /
  playwright-bdd is adopted **only** if non-dev profiles need to edit
  `.feature` scenarios (current decision: no). Run: `npm run test:e2e` (embedded mock backend).

## 5. Review

- One PR = one topic. No "while we're at it".
- 1 approval required; maintainers merge in **squash** (the final message
  stays a conventional commit thanks to the PR title — name it accordingly).
- The linked ticket moves to `status/review` when opened, `status/done` when merged.

## 6. Community plugins

Any plugin contribution must be under an **AGPL v3-compatible license** and follow
the manifest of [docs/en/PLUGIN_SYSTEM.md](docs/en/PLUGIN_SYSTEM.md). Plugins live in their own
repo and are referenced in the community registry.

## 7. Reporting a bug / an idea

Open an issue with the matching template (bug / feature / plugin). No security bugs in public: see [SECURITY.md](SECURITY.md).
