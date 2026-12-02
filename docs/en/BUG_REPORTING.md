# Reporting a bug

A good bug report = a fast fix. Everything is guided: open a
["Bug report" issue](https://github.com/mjcc30/auris/issues/new?template=bug_report.yml)
(the form pre-fills what it can), or click **"Report a bug"**
in the app: **Settings → Report a bug** opens the same form pre-filled
with the detected version, OS and audio output.

## What the form asks for

| Field | Why | Example |
|---|---|---|
| What happened? | The symptom, in one sentence | "Clicking an Opus track from the NAS, the UI freezes at 0:00" |
| Steps to reproduce | So the fix is verifiable | 1. Open the library 2. Click "Classic Vinyl HD Opus" |
| Expected behavior | The difference between the bug and normal | "The track starts playing" |
| Logs | The key to diagnosing | see below |
| Version | Which version you are running | Settings → System, or `auris --version` |
| OS / platform | Windows, Linux (RPi…), macOS, Docker | dropdown |
| DAC / audio output | An output bug depends on the device | "iBasso DC03-Pro (USB)" |
| Source | Local, NAS SMB, UPnP, HTTP, webradio… | dropdown |
| File format | The decoder depends on the format | "Opus 128 kbps", "FLAC 24/192", "DSD64" |

## How to collect logs

**From the UI**: Settings → Logs → "View logs" (the last 400 lines of the
log file), copy the part around the bug.

**From the command line**:

```bash
AURIS_LOG=debug auris serve 2>&1 | tee auris.log
# reproduce the bug, then Ctrl-C; attach auris.log to the issue
```

> **Censor before sending**: remove passwords, tokens, personal IP
> addresses and user paths from the logs. A report that leaks a NAS
> credential will be closed and the credential will have to be revoked.

## Best practices

- Search the [existing issues](https://github.com/mjcc30/auris/issues) first
  (no duplicates).
- One bug = one issue. Several problems = several issues.
- The smallest reproducing snippet (a single file, a single action)
  is worth more than a long description.
- Say whether the bug is **recent** (regression) or long-standing,
  and the version where it still worked if you know it.

## Security vulnerability

Do **not** create a public issue for a vulnerability. Follow
[SECURITY.md](https://github.com/mjcc30/auris/blob/main/SECURITY.md) (private disclosure).

## Maintainer side: triage and fix

- Labels: `type/bug` on creation, `status/backlog` → `status/triage` when a
  maintainer has enough info to reproduce it → `status/in-progress` on the fix →
  `status/done` on merge (automatic closing of the linked issue).
- A report without logs or reproducible steps goes to `status/triage` with a
  request for info — reply by commenting on the issue, it re-enters the flow.
- `AURIS_LOG=debug` logs + the source + the format cover ~90 % of
  diagnostics (decoder, network source, audio output, playback engine).
