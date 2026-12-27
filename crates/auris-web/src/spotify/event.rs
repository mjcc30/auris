//! Playback events of librespot: the `--onevent` script and its webhook.

use std::path::{Path, PathBuf};

use axum::{Json, extract::State};
use serde::Deserialize;

use super::{SpotStatus, err, push_log};
use crate::{ApiResult, AppState};

/// Writes the `--onevent` script that relays librespot events to the API.
pub(super) fn write_event_script(data_dir: &Path, port: u16) -> ApiResult<PathBuf> {
    std::fs::create_dir_all(data_dir).map_err(|e| err(format!("data-dir: {e}")))?;
    let (name, content) = if cfg!(windows) {
        (
            "auris-spotify-event.cmd",
            format!(
                "@echo off\r\ncurl -s -X POST \"http://127.0.0.1:{port}/api/spotify/event\" -H \"Content-Type: application/json\" -d \"{{\\\"event\\\":\\\"%PLAYER_EVENT%\\\",\\\"track_id\\\":\\\"%TRACK_ID%\\\",\\\"position_ms\\\":\\\"%POSITION_MS%\\\"}}\" >nul 2>&1\r\n"
            ),
        )
    } else {
        (
            "auris-spotify-event.sh",
            format!(
                "#!/bin/sh\ncurl -s -X POST \"http://127.0.0.1:{port}/api/spotify/event\" -H \"Content-Type: application/json\" -d \"{{\\\"event\\\":\\\"$PLAYER_EVENT\\\",\\\"track_id\\\":\\\"$TRACK_ID\\\",\\\"position_ms\\\":\\\"$POSITION_MS\\\"}}\" >/dev/null 2>&1\n"
            ),
        )
    };
    let path = data_dir.join(name);
    std::fs::write(&path, content).map_err(|e| err(format!("écriture {}: {e}", path.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    Ok(path)
}

#[derive(Deserialize)]
pub struct SpotEvent {
    event: Option<String>,
    track_id: Option<String>,
    position_ms: Option<String>,
}

/// Webhook called by the librespot `--onevent` script on each event.
pub async fn post_event(
    State(s): State<AppState>,
    body: Option<Json<SpotEvent>>,
) -> ApiResult<Json<SpotStatus>> {
    let ev = body
        .as_ref()
        .and_then(|b| b.event.clone())
        .unwrap_or_default();
    let track_id = body.as_ref().and_then(|b| b.track_id.clone());
    let position_ms = body.as_ref().and_then(|b| b.position_ms.clone());
    s.spotify.with_status(|st| {
        st.last_event = Some(ev.clone());
        if let Some(t) = &track_id {
            st.track_id = Some(t.clone());
        }
        if let Some(p) = &position_ms {
            st.position_ms = Some(p.clone());
        }
        push_log(&mut st.log, format!("event: {ev}"));
    });
    // On "Playing", we pause the Auris engine: librespot outputs on the
    // same sound card, both cannot play at the same time.
    if ev.eq_ignore_ascii_case("playing") {
        s.engine.pause();
    }
    Ok(Json(s.spotify.status()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_script_contient_le_port() {
        let dir = std::env::temp_dir().join(format!("auris-spotify-test-{}", std::process::id()));
        let p = match write_event_script(&dir, 3999) {
            Ok(p) => p,
            Err(_) => panic!("write_event_script a échoué"),
        };
        let content = std::fs::read_to_string(&p).unwrap();
        assert!(content.contains("http://127.0.0.1:3999/api/spotify/event"));
        assert!(content.contains("PLAYER_EVENT"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
