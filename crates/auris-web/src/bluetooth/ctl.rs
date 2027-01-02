//! Running `bluetoothctl`: reads are scripted through stdin, actions and
//! `--version` are given as arguments, pairing is a session of its own.

use std::process::{Output, Stdio};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use super::parse::{clean, ctl_failed, parse_version_line, strip_agent_errors};
use super::{BluetoothHub, CTL_TIMEOUT_SECS, SHOW_LIMIT, err};
use crate::{ApiError, ApiResult};

/// Both streams, without their terminal codes.
pub(super) fn output_text(out: &Output) -> String {
    clean(&format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    ))
}

impl BluetoothHub {
    pub(super) fn command(&self) -> Command {
        let mut cmd = Command::new(&self.bin);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        cmd
    }

    /// Why `bluetoothctl` did not start, in words for the user.
    pub(super) fn cannot_run(&self, e: std::io::Error) -> ApiError {
        let bin = &self.bin;
        err(if e.kind() != std::io::ErrorKind::NotFound {
            format!("could not run `{bin}` on the machine that runs Auris: {e}")
        } else if cfg!(target_os = "linux") {
            format!(
                "`{bin}` was not found on the machine that runs Auris: install the `bluez` package, then try again."
            )
        } else {
            "Auris cannot manage Bluetooth devices on this system: pair and connect them in the settings of the system, they then show as audio outputs.".to_string()
        })
    }

    /// The installed bluez, which answers even without bluetoothd. An error
    /// means there is no `bluetoothctl` to run.
    pub(super) async fn version(&self) -> ApiResult<String> {
        let child = self
            .command()
            .arg("--version")
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| self.cannot_run(e))?;
        let out = tokio::time::timeout(SHOW_LIMIT, child.wait_with_output())
            .await
            .map_err(|_| err("bluetoothctl --version: timeout"))?
            .map_err(|e| err(format!("bluetoothctl: {e}")))?;
        Ok(parse_version_line(&output_text(&out)))
    }

    /// Runs `bluetoothctl` with a scripted stdin, returns its output.
    pub(super) async fn run_ctl(&self, script: &str) -> ApiResult<String> {
        // without bluetoothd the real tool waits for it, whatever the command
        self.script(script, Duration::from_secs(CTL_TIMEOUT_SECS))
            .await?
            .ok_or_else(|| {
                err(format!(
                    "bluetoothctl gave no answer within {CTL_TIMEOUT_SECS} s: check that bluetoothd is running (`systemctl status bluetooth`)."
                ))
            })
    }

    /// Same, `None` when it still runs at `limit`: it is then killed.
    pub(super) async fn script(&self, script: &str, limit: Duration) -> ApiResult<Option<String>> {
        let mut child = self.command().spawn().map_err(|e| self.cannot_run(e))?;
        {
            let mut stdin = child.stdin.take().unwrap();
            stdin
                .write_all(script.as_bytes())
                .await
                .map_err(|e| err(format!("bluetoothctl stdin: {e}")))?;
            let _ = stdin.shutdown().await;
        }
        // dropping the future at the limit kills the process
        let Ok(waited) = tokio::time::timeout(limit, child.wait_with_output()).await else {
            return Ok(None);
        };
        let out = waited.map_err(|e| err(format!("bluetoothctl: {e}")))?;
        Ok(Some(output_text(&out)))
    }

    /// Runs one action as arguments with stdin closed: `bluetoothctl` then
    /// waits for the answer of bluez (#1107). The inner error is the line that
    /// says why it failed, the outer one means there was no answer at all.
    pub(super) async fn act(
        &self,
        verb: &[&'static str],
        mac: Option<&str>,
    ) -> ApiResult<Result<(), String>> {
        let child = self
            .command()
            .args(verb)
            .args(mac)
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| self.cannot_run(e))?;
        // dropping the future at the limit kills the process
        let out = tokio::time::timeout(self.action_limit, child.wait_with_output())
            .await
            .map_err(|_| self.no_answer())?
            .map_err(|e| err(format!("bluetoothctl: {e}")))?;
        let text = output_text(&out);
        Ok(match ctl_failed(&strip_agent_errors(&text)) {
            Some(line) => Err(line),
            None if out.status.success() => Ok(()),
            None => Err(last_line(&text).unwrap_or_else(|| out.status.to_string())),
        })
    }

    fn no_answer(&self) -> ApiError {
        err(format!(
            "bluetoothctl gave no answer within {} s and was stopped: check that the device is on and nearby, and that bluetoothd is running (`systemctl status bluetooth`).",
            self.action_limit.as_secs()
        ))
    }

    /// Pairs in one session, same results as [`Self::act`]. The request must
    /// leave after the agent is registered, which is when bluez makes the
    /// adapter pairable: sent earlier, the device is not bonded (#1107).
    pub(super) async fn pair_session(&self, mac: &str) -> ApiResult<Result<(), String>> {
        let mut child = self
            .command()
            // registered by itself at start; an `agent` command could not
            // change its capability afterwards (bluez 5.66 and 5.82)
            .args(["--agent", "NoInputNoOutput"])
            .spawn()
            .map_err(|e| self.cannot_run(e))?;
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut stderr = child.stderr.take().unwrap();
        let not_available = format!("Device {mac} not available");
        let session = async {
            let mut raw = Vec::new();
            let mut last = None;
            loop {
                raw.clear();
                if stdout.read_until(b'\n', &mut raw).await? == 0 {
                    // it left without an answer: give its last words
                    raw.clear();
                    stderr.read_to_end(&mut raw).await?;
                    let said = last_line(&clean(&String::from_utf8_lossy(&raw))).or(last);
                    return Ok(Err(said.unwrap_or_else(|| "bluetoothctl stopped".into())));
                }
                let text = clean(&String::from_utf8_lossy(&raw));
                for line in text.lines().map(str::trim) {
                    if line.contains("Agent registered") {
                        let request = format!("pair {mac}\n");
                        stdin.write_all(request.as_bytes()).await?;
                    } else if line.contains("Pairing successful") {
                        return Ok(Ok(()));
                    } else if line.contains("Failed to pair")
                        || line.contains("Failed to register agent:")
                        || line.contains("No default controller")
                        || line.contains(&not_available)
                    {
                        return Ok(Err(line.to_string()));
                    }
                }
                last = last_line(&text).or(last);
            }
        };
        // returning here drops the child, which kills it
        let answer: std::io::Result<_> = tokio::time::timeout(self.action_limit, session)
            .await
            .map_err(|_| self.no_answer())?;
        let answer = answer.map_err(|e| err(format!("bluetoothctl: {e}")))?;
        let _ = stdin.write_all(b"quit\n").await;
        let _ = tokio::time::timeout(SHOW_LIMIT, child.wait()).await;
        Ok(answer)
    }
}

fn last_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .map(str::to_string)
}
