# Orchestrating Auris with Timon

[Timon](https://github.com/ai-timon/timon) (AGPL-3.0, still 0.1.x) runs a team
of coding agents on the CLIs you are already signed in to: a planner splits a
job into tasks, each task is coded in its own git worktree, another agent
reviews the diff, and the job lands as **one pull request** that a human
merges. This page is the Auris setup. The rules agents follow stay in
`AGENTS.md`; the Timon-specific ones are in its *Timon orchestration* section.

**Subscriptions only.** Auris is developed on Claude Pro, GitHub Copilot
(Student Pack), Mistral Vibe Pro and Google AI Pro. Nothing here uses an API
key billed per token, and nothing should.

## 1. Install (Windows)

1. Set `TIMON_TELEMETRY=0` as a **user** environment variable before installing
   (`[Environment]::SetEnvironmentVariable('TIMON_TELEMETRY','0','User')`).
2. In a normal (non-admin) PowerShell: `irm https://timon-ai.com/install.ps1 | iex`.
   The installer is not code-signed: SmartScreen asks for confirmation.
3. On the first-run screen *Choose your LLM*, press **Turn them off** for usage
   statistics too: the docs do not guarantee that a user variable reaches the
   `TimonOrchestrator` scheduled task. Account creation still emails a code
   through Timon's server (`timon user create-admin` works offline).
4. Merge this into `%USERPROFILE%\.timon\timon.config.json` (keep the keys
   already there; never edit its `version`):

   ```json
   {
     "telemetry": { "enabled": false },
     "settings": {
       "TIMON_MAX_PARALLEL": 2,
       "TIMON_MISSION_TITLE_MODEL": "off"
     }
   }
   ```

   `TIMON_MAX_PARALLEL` caps running tasks (AGENTS.md WIP rule and CI cost);
   generated conversation titles would spend a model call per chat.
   **Settings → System → Privacy** must then read *Off*.
5. Keep both listeners on loopback (the default). No remote access, no tunnel.

For overnight jobs: `timon service session-mode always`, Windows automatic
sign-in, and sleep set to *Never* (a scheduled task does not run while Windows
sleeps).

## 2. Connect the four subscriptions

All of them sign in under your own Windows account, in a terminal of the
machine that runs Timon. Then `timon backends` lists the exact backend names
used below.

| Subscription | Backend | Set up | Watch out |
|---|---|---|---|
| Claude Pro | Claude Code | **Settings → AI models → Providers → Claude → Sign in** | quota gauge shown |
| GitHub Copilot | Copilot CLI | `npm install -g @github/copilot`, then `copilot login` | every prompt is a premium request; never picked as an automatic fallback unless you name it |
| Mistral Vibe Pro | `acp-mistral-vibe` | **Add a provider → From the catalog → Mistral Vibe**, then `& "$env:USERPROFILE\.timon\providers\acp-registry\agents\mistral-vibe\<version>\vibe-acp.exe" --setup` and choose **your Mistral account** | an API key, or pay-as-you-go credits enabled in the Mistral console, bill per token: keep both off. No quota gauge |
| Google AI Pro | Antigravity (`agy`) | `irm https://antigravity.google/cli/install.ps1 \| iex`, then run `agy` once and sign in with your personal Google account | Timon has tested it on Linux only; Google's terms changed twice in 2026 (read section 6 of the [Antigravity terms](https://antigravity.google/terms/)); turn off model training on your Google account |

Never add a **Compatible endpoint**, `timon backend add`, Ollama Cloud, Kimi,
GLM, LLMTR or an API key in the vault: those are billed per token.

## 3. Register Auris

Prerequisites: `gh` 2.72 or later signed in (`winget install GitHub.cli`, or,
on Windows editions without winget such as LTSC, `gh.exe` from the
`gh_<version>_windows_amd64.zip` of [cli/cli releases](https://github.com/cli/cli/releases)
in a folder on `PATH`; then `gh auth login`), and an `origin` remote **without a token in its URL** —
Timon refuses such URLs, and on Windows agents could read them:

```powershell
git remote set-url origin https://github.com/mjcc30/auris.git
gh auth setup-git          # credentials come from gh, not from the URL
```

Then, from the repository root:

```powershell
timon project create auris --name "Auris" --cwd "$PWD"
timon project set-integration auris --mode pr --account <your-github-login> --remote-url https://github.com/mjcc30/auris.git
timon project get-integration auris --check
timon memory rule add "Read AGENTS.md and HANDOFF.md at the repository root before any change and follow them; they override your defaults." --scope project --project auris --kind decision
```

`--mode pr` is mandatory for Auris: a job never merges into `main` on your
machine; Timon pushes its integration branch (never forced) and opens the PR,
and **the merge stays mjcc30's gesture on GitHub** (AGENTS.md merge gate).
Timon's runtime preamble already tells every agent to read the `AGENTS.md` or
`CLAUDE.md` at the root of its working folder; the memory rule, injected into
every agent of the project whatever its CLI, adds `HANDOFF.md` and makes both
binding.

## 4. Spread the work over the subscriptions

Each Kanban stage goes to the agent that holds the project's role. A split that
keeps any single quota from draining:

| Role | Primary | Fallback |
|---|---|---|
| `code` | Claude Code | Copilot |
| `review` | Copilot (another model family than the coder) | Antigravity |
| `merge` | Mistral Vibe | Copilot |
| `doc` (librarian) | Mistral Vibe | Antigravity |

```powershell
timon project roles auris                                  # who holds what
timon project set-role auris code <agent> --backend <backend> --permission-mode acceptEdits
timon series fallback set --scope code --backend <backend>  # repeat per scope
```

Every fallback must be one of the four subscription backends. With no fallback,
a task stopped by a quota waits and restarts on its own when the quota reopens.

**Commands agents may run unattended.** A Kanban task cannot ask you anything:
a command outside its allowed tools is refused on the spot. Give the coder and
the reviewer narrow patterns (never `bypassPermissions`, never a bare `Bash`):

```powershell
timon agent update <agent> --allowed-tools "Bash(cargo fmt:*)" "Bash(cargo clippy:*)" "Bash(cargo test:*)" "Bash(npm run:*)" "Bash(npx tsc:*)" "Bash(python tools/i18n-audit.py)" "Bash(git:*)"
```

(`timon agent update --help` gives the list syntax of your version.)

## 5. Running a job

1. Create the topic branch yourself, so it follows AGENTS.md naming (the
   project prefix `feat/` applies only to names Timon proposes):
   `git branch fix/<scope>-<N> origin/main`.
2. In the orchestrator chat, describe the issue (`Issue #N: …`). In the
   planner's **Advanced**, pick **Existing** → `fix/<scope>-<N>` and keep
   **Open a PR to main**.
3. The `full` pipeline codes, reviews (three rounds at most, then *Blocked*),
   merges each task into the topic branch, and a final task opens the PR.
4. CI runs as usual. For a PR touching `ui/`, add the before/after screenshots
   to its body; mjcc30 reviews and squash-merges on GitHub. Timon checks every
   few minutes whether the branch's content reached `main` (a squash merge
   counts) and closes the job. If `main` changed the same lines since, that
   proof fails: record the merge with
   `timon task mark-merged <task> --sha <squash commit>`.

`timon stop project auris` blocks every pending and running task at once.

## 6. Worktrees and the build cache

- Tasks run in worktrees on `timon/task/<id>` branches, removed once the chain
  is done. Timon links the main checkout's `node_modules` into each one.
- `.worktreelinks` (repository root) also links `target`, so a task reuses the
  main checkout's cargo build instead of starting cold. Parallel builds wait on
  cargo's lock. This is why `.gitignore` lists `/target` without a trailing
  slash: a link must be ignored as a file.
- `cargo mutants` fails inside a worktree whose folders are links (os error
  1314, see HANDOFF.md): run it on a `git ls-files` copy, as before.
- **Windows has no mission sandbox**: an agent runs with your whole account
  (home folder, `~/.ssh`, `~/.timon`). Keep permission modes at `acceptEdits`
  or `default`.

## 7. From VS Code

There is no VS Code extension. Run the `timon` CLI from the integrated
terminal (`timon task create`, `timon task list`, `timon doctor`), and open a
task's worktree with `code <path>`, the path given by
`timon worktree info <task-id>` or `git worktree list`. Timon's own MCP
endpoint for external clients is still an unpublished draft in its docs.
