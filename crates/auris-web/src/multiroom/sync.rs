//! Synchronized playback: clock probing and group commands (#94).

use super::*;

/// Sync margin added to start_at (network buffer + processing).
const SYNC_DELAY_MS: u64 = 1500;

/// Keeps the sample with minimal RTT (the NTP-like offset is all the more
/// reliable as the RTT is low) — pure function, unit-tested (#94).
fn best_of(samples: &[(i64, u64)]) -> Option<(i64, u64)> {
    samples.iter().min_by_key(|(_, rtt)| *rtt).copied()
}

/// Probes `/api/multiroom/clock` once: returns (offset_ms, rtt_ms).
async fn clock_probe(client: &reqwest::Client, base: &str) -> Option<(i64, u64)> {
    let t0 = now_ms() as i64;
    let resp = client
        .get(format!("{base}/api/multiroom/clock"))
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .ok()?;
    let t1 = now_ms() as i64;
    let v: serde_json::Value = resp.json().await.ok()?;
    let peer_now = v.get("now_ms")?.as_i64()?;
    let rtt = (t1 - t0).max(0) as u64;
    Some((peer_now - (t0 + rtt as i64 / 2), rtt))
}

/// Estimates a peer's clock offset over several probes (3) and keeps
/// the best RTT (#94) — async version (from a handler).
async fn estimate_clock(client: &reqwest::Client, base: &str) -> Option<PeerClock> {
    let mut samples = Vec::new();
    for _ in 0..3 {
        if let Some(s) = clock_probe(client, base).await {
            samples.push(s);
        }
    }
    let (offset_ms, rtt_ms) = best_of(&samples)?;
    Some(PeerClock {
        offset_ms,
        rtt_ms,
        measured_ms: now_ms(),
    })
}

/// Blocking variant for the beacon loop (dedicated thread, #94).
pub(super) fn estimate_clock_blocking(base: &str) -> Option<PeerClock> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .ok()?;
    let mut samples = Vec::new();
    for _ in 0..3 {
        let t0 = now_ms() as i64;
        let resp = client
            .get(format!("{base}/api/multiroom/clock"))
            .send()
            .ok()?;
        let t1 = now_ms() as i64;
        let v: serde_json::Value = resp.json().ok()?;
        let peer_now = v.get("now_ms")?.as_i64()?;
        let rtt = (t1 - t0).max(0) as u64;
        samples.push((peer_now - (t0 + rtt as i64 / 2), rtt));
    }
    let (offset_ms, rtt_ms) = best_of(&samples)?;
    Some(PeerClock {
        offset_ms,
        rtt_ms,
        measured_ms: now_ms(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receive {
    pub action: String,
    #[serde(default)]
    pub uri: Option<String>,
    /// start time expressed in the receiver's clock (unix ms).
    #[serde(default)]
    pub start_at_ms: Option<u64>,
    #[serde(default)]
    pub position_secs: Option<f64>,
    #[serde(default)]
    pub volume: Option<u8>,
}

/// Applies a command received from another group member.
pub(super) fn apply_receive(state: &AppState, r: Receive) {
    match r.action.as_str() {
        "play" => {
            if let Some(uri) = r.uri.clone() {
                match r.start_at_ms {
                    Some(at) => {
                        // Snapcast-style dated start (#94): we preload
                        // the track immediately (stream opening + decoding
                        // during the sync window), pause, then
                        // resume exactly at the said time — the residual latency
                        // is only that of the resume (~1 buffer).
                        let engine = state.engine.clone();
                        let pos = r.position_secs.unwrap_or(0.0);
                        tokio::spawn(async move {
                            engine.play_uri(uri);
                            if pos > 0.0 {
                                engine.seek(pos);
                            }
                            engine.pause();
                            let now = now_ms();
                            if at > now {
                                tokio::time::sleep(Duration::from_millis(at - now)).await;
                            }
                            engine.resume();
                        });
                    }
                    None => {
                        state.engine.play_uri(uri);
                        if let Some(pos) = r.position_secs
                            && pos > 0.0
                        {
                            state.engine.seek(pos);
                        }
                    }
                }
            }
        }
        "pause" => state.engine.pause(),
        "stop" => state.engine.stop(),
        "seek" => {
            if let Some(pos) = r.position_secs {
                state.engine.seek(pos);
            }
        }
        "volume" => {
            if let Some(v) = r.volume {
                state.engine.set_volume(v);
            }
        }
        other => tracing::debug!("multiroom: action reçue inconnue {other}"),
    }
}

/// Sends a command to a peer; returns true if accepted (HTTP 2xx).
async fn send_to_peer(client: &reqwest::Client, base: &str, r: &Receive) -> bool {
    client
        .post(format!("{base}/api/multiroom/receive"))
        .timeout(Duration::from_secs(5))
        .json(r)
        .send()
        .await
        .map(|resp| resp.status().is_success())
        .unwrap_or(false)
}

#[derive(Debug, Serialize)]
pub struct GroupActionReport {
    pub group: String,
    pub action: String,
    pub ok: Vec<String>,
    pub failed: Vec<String>,
}

/// Broadcasts an action to all group members (local included).
pub(super) async fn broadcast(
    state: &AppState,
    group_id: &str,
    action: &str,
    uri: Option<String>,
    position: Option<f64>,
    volume: Option<u8>,
    only_member: Option<&str>,
) -> Result<GroupActionReport, String> {
    let groups = state.multiroom.groups();
    let grp = groups
        .iter()
        .find(|g| g.id == group_id)
        .cloned()
        .ok_or_else(|| format!("groupe inconnu: {group_id}"))?;
    let client = reqwest::Client::new();
    let mut ok: Vec<String> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    for member in &grp.members {
        if let Some(only) = only_member
            && member != only
        {
            continue;
        }
        if member == &state.multiroom.self_id {
            let r = Receive {
                action: action.to_string(),
                uri: uri.clone(),
                start_at_ms: None,
                position_secs: position,
                volume,
            };
            apply_receive(state, r);
            ok.push("local".to_string());
        } else {
            let peer = state
                .multiroom
                .peers()
                .into_iter()
                .find(|p| &p.id == member);
            let Some(peer) = peer else {
                failed.push(format!("{member} (hors ligne)"));
                continue;
            };
            // master clock: start_at expressed in the peer's clock (#94) —
            // offset cached by the beacon, re-probed if stale
            let clock = match state.multiroom.peer_clock(member) {
                Some(c) if c.fresh() => Some(c),
                _ => {
                    let c = estimate_clock(&client, &peer.base).await;
                    if let Some(c) = c {
                        state.multiroom.set_peer_clock(member, c);
                    }
                    c
                }
            };
            let start_at_ms =
                clock.map(|c| (now_ms() as i64 + c.offset_ms + SYNC_DELAY_MS as i64) as u64);
            let r = Receive {
                action: action.to_string(),
                uri: uri.clone(),
                start_at_ms,
                position_secs: position,
                volume,
            };
            if send_to_peer(&client, &peer.base, &r).await {
                ok.push(peer.name);
            } else {
                failed.push(peer.name);
            }
        }
    }
    Ok(GroupActionReport {
        group: grp.name,
        action: action.to_string(),
        ok,
        failed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn best_of_garde_le_rtt_minimal() {
        // (offset, rtt) — we keep the fastest sample
        assert_eq!(best_of(&[(5, 40), (2, 12), (9, 25)]), Some((2, 12)));
        assert_eq!(best_of(&[]), None);
        assert_eq!(best_of(&[(7, 3)]), Some((7, 3)));
        // at equal RTT, the first wins (min_by_key is stable)
        assert_eq!(best_of(&[(1, 10), (2, 10)]), Some((1, 10)));
    }

    #[test]
    fn receive_deserialize_defaults() {
        let r: Receive = serde_json::from_str(r#"{"action":"pause"}"#).unwrap();
        assert_eq!(r.action, "pause");
        assert!(r.uri.is_none() && r.start_at_ms.is_none() && r.volume.is_none());
    }
}
