# Agent benchmark (`tools/bench`)

A reusable, frozen suite to compare models/agents on Auris work: quality
against cost. **Phase 1 covers two roles: `code` and `review`.** Nothing here
runs a real trial by itself: a real run needs `--confirm-spend`.

| File | Job |
|---|---|
| `tasks/<id>/task.json` | one frozen task (see schema below) |
| `tasks/<id>/review.patch` | review tasks only: the diff the reviewer sees |
| `models.json` | candidate (backend, model) pairs, from `timon backends` |
| `prices.json` | USD per million tokens, official price per entry (`source` + `checked`) |
| `run.py` | runs trials, appends one JSON line each |
| `score.py` | turns `results.jsonl` into a Markdown table and JSON |
| `taskspec.py`, `gitops.py`, `agent.py`, `verify.py`, `pricing.py` | task schema, git plumbing, `timon` wrapper, checks, costs |

## The suite

| Task | Role | Source (already merged in `main`) | What it measures |
|---|---|---|---|
| `code-fold-695` | code | #695, search ignores case/accents | feature, Rust + tests, two crates |
| `code-dac-656` | code | #658, DAC not reopened | bug fix, reproduce first, large file |
| `code-readahead-663` | code | #675, HTTP read-ahead | bug fix on measured cause, networking |
| `code-tidal-724` | code | commit `e08f9255`, account id in clear text | security cleanup, removal, web |
| `review-injected-589` | review | #660 with **3 injected bugs** | recall on real-looking security bugs |
| `review-clean-530` | review | #778 unmodified | false-positive rate |

Every `task.json` says why its PR was chosen (`why_chosen`). The refactor
(#617) is not in `main` yet, so the suite holds no refactor task: add one when
it lands. The review bugs are injected by hand because no merged Auris PR had a
small, self-contained, still reproducible bug found in review.

## Protocol

1. **Snapshot, not worktree.** The base commit is exported with `git archive`
   into a fresh one-commit repository (`D:\projects\auris\wt-bench-<run>-<n>`).
   The agent cannot read the solution from `git log`, and the snapshot has no
   remote, so it cannot push. `.cargo/config.toml` there points Cargo at
   `D:\projects\auris\target-bench-<run>-<n>` (kept out of every diff).
2. **Agent.** `timon spawn` cannot force a backend or model, so `run.py` keeps
   agents named `bench-<backend>-<model>-s<slot>` (created on first use,
   retargeted with `timon agent update` before each trial; they stay in Timon
   afterwards, delete them from the app if you do not want them). They get
   `acceptEdits`, a narrow tool list, and `git push`, `gh` and `timon` denied.
3. **Code trials.** The agent gets only the prompt. After its turn:
   `cargo check` (builds), `cargo clippy -D warnings` (clean), then the hidden
   tests of the original PR are copied over the tree and run. The agent's
   diff is saved in `results/<date>/diffs/`.
4. **Review trials.** The PR diff (`review.patch`) is applied and committed on
   the snapshot; the agent reviews `git show HEAD` and must answer with a JSON
   array of findings. A finding matches an expected issue when its file path
   ends with one of the issue's `files` and one of its `keywords` appears in
   the title or explanation. Blocker/major/medium findings that match nothing
   are false positives; minor and nit are free.
5. **Cleanup.** Snapshot and build folder are deleted after every trial, even
   on failure. At most **2 trials run in parallel**. Never use C: (the runner
   refuses a C: root); sockets are 127.0.0.1 only.

```bash
python tools/bench/run.py --dry-run                      # validate the whole suite, launch nothing
python tools/bench/run.py --confirm-spend --attempts 3 \
    --models claude/sonnet acp-mistral-vibe/mistral-5-0-flash --tasks code-fold-695 review-clean-530
python tools/bench/score.py tools/bench/results/<date>/results.jsonl
```

`--dry-run` checks: schema of every task, base and solution commits exist, hidden
test files exist at the solution commit and are not named in the prompt, review
patches apply on their base, every model has a price entry, `timon` is on the PATH.

## Result line (`results.jsonl`)

`run_id, trial_id, task_id, role, backend, model, attempt, started_at, success,
error, mission_id, input_tokens, output_tokens, cache_read_tokens, retries,
blocks, duration_s, cost_usd` plus, for code: `build_ok, clippy_ok, hidden_ok`,
and for review: `expected, matched, false_positives`. `null` means "not
reported", never 0.

## Quality score (0-100, per trial)

- **code** = 60 hidden tests pass + 10 it builds (free when the tests pass) + 20
  clippy clean + 10 autonomy (10 with no retry/block, 5 with one, 0 with two or
  more). An agent error scores 0.
- **review** = 70 x recall of expected issues + 30 x (1 - min(1, false_positives / 3)).
  A clean diff has no recall: 100 x (1 - min(1, false_positives / 3)).

`success` is stricter: hidden tests **and** clippy (code); every expected issue
found and no false positive (review). `score.py` reports, per role and model:
success rate, mean quality, mean cost per trial, `quality/$`
(mean quality / mean cost), mean duration.

## Costs

Cost = tokens x `prices.json`. **Prices are official, checked on 2026-12-19**:
each entry carries its `source` (URL) and `checked` date. Rule: **no official
price = the model is excluded** — it moves to `excluded` in `models.json` with
the reason, never an invented number. A price left `null` makes the cost and
the `quality/$` of that model print `n/a`, and one unknown trial makes the
model's mean unknown.

Candidates and prices (USD per million tokens, input / output / cache read):

| Model | Billing | Input | Output | Cache read | Source |
|---|---|---|---|---|---|
| acp-mistral-vibe/mistral-5-0-nano | token | 0.105 | 0.30 | 0.0125 | https://docs.mistral.ai/inference/pricing |
| acp-mistral-vibe/mistral-5-0-flash | token | 0.21 | 0.60 | 0.025 | https://docs.mistral.ai/inference/pricing |
| acp-mistral-vibe/mistral-large-4 | token | 0.70 | 2.10 | 0.07 | https://docs.mistral.ai/inference/pricing |
| acp-mistral-vibe/zai-glm-5-3 | token | 1.40 | 4.40 | 0.14 | https://docs.mistral.ai/inference/pricing |
| acp-mistral-vibe/zai-glm-5-3-flash | token | 0.15 | 0.50 | 0.03 | https://docs.mistral.ai/inference/pricing |
| acp-mistral-vibe/deepseek-v4-1-flash-1017 | token | 0.30 | 1.20 | 0.007 | https://docs.mistral.ai/inference/pricing |
| claude/opus (Opus 5.5) | subscription | 4.00 | 20.00 | 0.20 | https://platform.claude.com/docs/en/about-claude/pricing |
| claude/sonnet (Sonnet 5.5) | subscription | 2.00 | 10.00 | 0.10 | https://platform.claude.com/docs/en/about-claude/pricing |
| claude/haiku (Haiku 5.5) | subscription | 0.10 | 0.50 | 0.01 | https://platform.claude.com/docs/en/about-claude/pricing |
| codex/gpt-5.6-luna | subscription | 0.20 | 1.20 | 0.02 | https://developers.openai.com/api/docs/models/gpt-5.6-luna.md |

The suite benchmarks **10 distinct candidates**, listed in the table above:
6 Mistral Vibe (mistral-5-0-nano, mistral-5-0-flash, mistral-large-4,
zai-glm-5-3, zai-glm-5-3-flash, deepseek-v4-1-flash-1017), 3 Claude (haiku,
sonnet, opus) and 1 Codex (gpt-5.6-luna, review role only).

Excluded (no official price found on 2026-12-19, re-check when Mistral lists
them): acp-mistral-vibe/mistral-medium-3.5, acp-mistral-vibe/devstral-small.
`mistral-large-4-0` is **not** excluded: it is the canonical id of Mistral
Large 4 (alias `mistral-large-4`) per the local Vibe model catalog
(`~/.vibe/model_catalog_cache.json`, label "Mistral Large 4", checked
2026-12-19). It is benchmarked once, as `acp-mistral-vibe/mistral-large-4`,
and priced from the "Mistral Large 4" line of the official page
(https://docs.mistral.ai/inference/pricing, 2026-12-19); see `notes` in
`models.json`.

**Claude and Codex are subscriptions** (`"billing": "subscription"`): there is
no per-token bill. Their `input_per_m`/`output_per_m`/`cache_read_per_m` hold
the public API price of the same model, and `estimate` says so: the figure is
an API-equivalent cost, not money spent. Haiku's price is valid up to 100000
prompt tokens; beyond that it is 0.50 / 2.50 with cache read 0.05 — the
long-context tier is not modeled.

## Add a model

Add `{"backend": ..., "model": ...}` (optionally `"roles": ["review"]`) to
`models.json` using names from `timon backends`, and a `backend/model` entry
to `prices.json` with its official price (`source` URL + `checked` date). A
model with no official price is not a candidate: it goes to `excluded` in
`models.json` with the reason. `--dry-run` fails without the price entry.

## Add a task

1. Pick a PR already merged in `main`, small, with a test in a **separate**
   file (hidden tests are whole files copied from the solution commit).
2. Create `tasks/<id>/task.json` (the directory name is the id):
   `id, role, title, base_commit` (full sha of the PR's parent), `source_pr`,
   `why_chosen`, `prompt` (the problem, never the solution or the hidden test
   file names), `success_criteria`, and
   - code: `verification.test_commands` (argv lists), `verification.clippy_packages`,
     `verification.hidden_tests.{solution_commit, files}`;
   - review: `review.patch_file`, `review.clean`, `review.expected_issues`
     (`id, files, keywords, description`; none exactly when `clean`).
   For a review patch: `git diff <base> <pr> -- <paths> > review.patch`, then
   inject bugs by editing lines in place.
3. `python tools/bench/run.py --dry-run` and `python -m unittest tools.test_bench`.

## Reproducibility rules

- Tasks are frozen by full commit sha; never edit a task after a result exists,
  add a new id instead.
- One model, one task, **at least 3 attempts**: agents are non-deterministic;
  compare success rates, not single runs.
- Same machine class and Rust toolchain for every model of a comparison; do not
  mix results of different `run_id`s taken on different hosts.
- Record the `timon` and CLI versions next to a published table.
- Hidden tests never enter the prompt, the snapshot or the agent's reach.

## Known limits

- **A trial burns 2.5 to 3.4 million input tokens** (measured: Flash 3.38 M in /
  31 k out, Nano 2.50 M / 43 k): the context is resent every turn. Without a
  cache split in `timon status` the cost bills every input token at the full
  rate, so it is an upper bound; when the status carries a cache-read count it
  is billed at `cache_read_per_m`. Use `--max-trials` and `--budget-usd` to cap a run.
- The runner ends each mission (`timon kill`) before checking or cleaning up,
  writes the diff and the result line first, and never aborts on a folder that
  stays locked: it lists those folders at the end of the run.

- `timon status` has no frozen schema: `agent.extract_usage` walks the JSON for
  token and retry fields and returns `null` when it finds none. Check one real
  status document before trusting token and cost columns.
- Review matching is by file and keyword, so a correct finding in other words
  can be missed (lower recall) and an unrelated finding that reuses a keyword can
  count as a hit. Read the findings of surprising runs.
- Injected bugs are hand-made; a model may find a bug the suite does not list
  (counted as a false positive if it is blocker/major/medium).
- One clean review task gives a coarse false-positive rate.
- `code-dac-656` needs no sound card, but behaves differently with one (the test
  accepts both outcomes).
- Subscription backends have quotas: a long run can be throttled mid-way; such
  trials show an `error`.
- Agents created by the runner stay in Timon (no delete in the CLI).
