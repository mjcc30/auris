//! Discord Rich Presence — #115.
//!
//! Publie la lecture en cours dans le profil Discord de l'utilisateur via
//! l'IPC local de Discord (pipe `discord-ipc-N`) : aucun trafic réseau,
//! handshake puis `SET_ACTIVITY` sur le pipe. Protocole binaire : header
//! 8 octets (u32 LE opcode, u32 LE longueur) + payload JSON UTF-8.
//!
//! Le `client_id` est celui d'une application enregistrée sur
//! <https://discord.com/developers/applications> (aucune approbation requise
//! pour la Rich Presence). Si Discord n'est pas lancé, la présence est
//! simplement ignorée (reconnexion au prochain tick).

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use auris_core::{DiscordSettings, PlayStatus, Track};
use serde_json::{json, Value};

use crate::AppState;

/// Cadence de rafraîchissement de la présence (Discord recommande ~15 s ;
/// 5 s permet de capter les changements de piste rapidement).
const RP_TICK_SECS: u64 = 5;
/// Opcodes IPC Discord.
const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
/// Taille max d'une trame lue (1 MiB) — garde-fou.
const MAX_FRAME: usize = 1 << 20;
/// Discord tronque `details`/`state` à 128 caractères.
const MAX_FIELD: usize = 128;

pub fn discord_cfg(s: &AppState) -> DiscordSettings {
    s.settings.read().unwrap().discord.clone()
}

/// Encode une trame IPC : header 8 octets (opcode, longueur, little-endian)
/// suivi du payload JSON.
pub fn encode_frame(opcode: u32, payload: &str) -> Vec<u8> {
    let len = payload.len() as u32;
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&opcode.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(payload.as_bytes());
    out
}

/// Décode une trame complète (8 octets d'en-tête + payload).
pub fn decode_frame(buf: &[u8]) -> Option<(u32, String)> {
    if buf.len() < 8 {
        return None;
    }
    let op = u32::from_le_bytes(buf[0..4].try_into().ok()?);
    let len = u32::from_le_bytes(buf[4..8].try_into().ok()?) as usize;
    if len > MAX_FRAME || buf.len() < 8 + len {
        return None;
    }
    let payload = String::from_utf8_lossy(&buf[8..8 + len]).into_owned();
    Some((op, payload))
}

/// Lit une trame depuis un flux (bloquant).
fn read_frame(r: &mut impl Read) -> std::io::Result<(u32, String)> {
    let mut h = [0u8; 8];
    r.read_exact(&mut h)?;
    let len = u32::from_le_bytes(h[4..8].try_into().unwrap()) as usize;
    if len > MAX_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "trame IPC trop grande",
        ));
    }
    let mut b = vec![0u8; len];
    r.read_exact(&mut b)?;
    let mut full = Vec::with_capacity(8 + len);
    full.extend_from_slice(&h);
    full.extend_from_slice(&b);
    decode_frame(&full)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "trame IPC invalide"))
}

/// Chemins candidats des pipes IPC Discord (`discord-ipc-0` … `discord-ipc-9`).
pub fn ipc_pipe_paths() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        (0..10)
            .map(|i| PathBuf::from(format!(r"\\.\pipe\discord-ipc-{i}")))
            .collect()
    }
    #[cfg(not(windows))]
    {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Ok(d) = std::env::var("XDG_RUNTIME_DIR") {
            if !d.is_empty() {
                dirs.push(PathBuf::from(d));
            }
        }
        if let Ok(d) = std::env::var("TMPDIR") {
            if !d.is_empty() {
                dirs.push(PathBuf::from(d));
            }
        }
        dirs.push(PathBuf::from("/tmp"));
        let mut v = Vec::with_capacity(dirs.len() * 10);
        for d in dirs {
            for i in 0..10 {
                v.push(d.join(format!("discord-ipc-{i}")));
            }
        }
        v
    }
}

/// Ouvre le premier pipe IPC disponible et effectue le handshake
/// (`{"v":1,"client_id":…}`, réponse READY attendue).
fn handshake(client_id: &str) -> Result<std::fs::File, String> {
    let mut last = String::from("aucun pipe trouvé");
    for p in ipc_pipe_paths() {
        let mut f = match std::fs::OpenOptions::new().read(true).write(true).open(&p) {
            Ok(f) => f,
            Err(e) => {
                last = format!("{}: {e}", p.display());
                continue;
            }
        };
        let hs = json!({ "v": 1, "client_id": client_id }).to_string();
        if let Err(e) = f.write_all(&encode_frame(OP_HANDSHAKE, &hs)) {
            last = format!("{}: écriture: {e}", p.display());
            continue;
        }
        let _ = f.flush();
        match read_frame(&mut f) {
            Ok((OP_FRAME, payload)) if payload.contains("READY") => {
                // Thread drain : Discord envoie un DISPATCH par commande + des
                // événements ; on lit en continu pour ne pas remplir le pipe.
                if let Ok(mut r) = f.try_clone() {
                    std::thread::spawn(move || while read_frame(&mut r).is_ok() {});
                }
                return Ok(f);
            }
            Ok((op, payload)) => {
                last = format!("{}: opcode {op}, payload: {payload}", p.display());
            }
            Err(e) => {
                last = format!("{}: lecture: {e}", p.display());
            }
        }
    }
    Err(format!("Discord introuvable via IPC ({last})"))
}

/// Tronque à 128 caractères (limite Discord) en coupant proprement.
fn clip(s: &str) -> String {
    if s.chars().count() <= MAX_FIELD {
        s.to_string()
    } else {
        s.chars().take(MAX_FIELD - 1).collect::<String>() + "…"
    }
}

/// Construit l'objet `activity` pour une piste (type 2 = « écoute »).
pub fn build_activity(t: &Track, start_ts: i64) -> Value {
    let details = if t.title.trim().is_empty() {
        "Écoute de musique".to_string()
    } else {
        clip(&t.title)
    };
    let mut state = clip(&t.artist);
    if !t.album.trim().is_empty() {
        state = clip(&format!("{} — {}", t.artist, t.album));
    }
    let mut timestamps = json!({ "start": start_ts });
    if let Some(d) = t.duration_secs {
        if d.is_finite() && d > 0.0 {
            timestamps["end"] = json!(start_ts + d as i64);
        }
    }
    json!({
        "details": details,
        "state": state,
        "type": 2,
        "timestamps": timestamps,
    })
}

/// Nonce unique par commande (identifiant de requête IPC, sans valeur crypto).
fn new_nonce() -> String {
    format!(
        "auris-{}-{}", // codeql[hard-coded-cryptographic-value] — préfixe lisible, pas une clé
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    )
}

/// Envoie `SET_ACTIVITY` (ou efface la présence si `activity` est None).
fn send_activity(
    f: &mut std::fs::File,
    activity: Option<Value>,
    nonce: String,
) -> Result<(), String> {
    let args = json!({
        "pid": std::process::id(),
        "activity": activity.unwrap_or(Value::Null),
    });
    let payload = json!({
        "cmd": "SET_ACTIVITY",
        "args": args,
        "nonce": nonce,
    })
    .to_string();
    f.write_all(&encode_frame(OP_FRAME, &payload))
        .map_err(|e| e.to_string())?;
    f.flush().map_err(|e| e.to_string())?;
    Ok(())
}

/// Valide la configuration : handshake IPC réel. Utilisé par `POST /api/discord/test`.
pub async fn test(cfg: &DiscordSettings) -> Result<Value, String> {
    let cid = cfg.client_id.trim().to_string();
    if cid.is_empty() {
        return Err("client_id vide (Réglages → Discord)".into());
    }
    if !(18..=20).contains(&cid.len()) || !cid.chars().all(|c| c.is_ascii_digit()) {
        return Err("client_id invalide : 18 à 20 chiffres attendus".into());
    }
    tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let _f = handshake(&cid)?;
        Ok(json!({ "ok": true, "detail": "Discord détecté — handshake IPC réussi" }))
    })
    .await
    .map_err(|e| format!("join: {e}"))?
}

/// Tâche de fond : présence Discord. Poll toutes les 5 s, reconnecte
/// automatiquement si le pipe casse (Discord relancé, etc.).
pub fn spawn_rp(state: AppState) {
    tokio::spawn(async move {
        let conn: Arc<Mutex<Option<std::fs::File>>> = Arc::new(Mutex::new(None));
        let mut last_track: Option<String> = None;
        let mut start_ts: i64 = 0;
        let mut cleared = true;
        let mut ticker = tokio::time::interval(Duration::from_secs(RP_TICK_SECS));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let cfg = discord_cfg(&state);
            let on = cfg.enabled && !cfg.client_id.trim().is_empty();
            if !on {
                if !cleared {
                    let conn2 = conn.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let mut g = conn2.lock().unwrap();
                        if let Some(f) = g.as_mut() {
                            let _ = send_activity(f, None, new_nonce());
                        }
                        *g = None;
                    })
                    .await;
                    cleared = true;
                    last_track = None;
                }
                continue;
            }
            let st = state.engine.state();
            let cur = match (&st.current, st.status) {
                (Some(t), PlayStatus::Playing) | (Some(t), PlayStatus::Paused) => Some(t.clone()),
                _ => None,
            };
            let activity = match &cur {
                Some(t) => {
                    if last_track.as_deref() != Some(t.id.as_str()) {
                        last_track = Some(t.id.clone());
                        start_ts = chrono::Utc::now().timestamp();
                        cleared = false;
                    }
                    Some(build_activity(t, start_ts))
                }
                None => {
                    last_track = None;
                    None
                }
            };
            if activity.is_none() && cleared {
                continue;
            }
            let conn2 = conn.clone();
            let cid = cfg.client_id.trim().to_string();
            let act = activity.clone();
            let res = tokio::task::spawn_blocking(move || -> Result<(), String> {
                let mut guard = conn2.lock().unwrap();
                if guard.is_none() {
                    *guard = Some(handshake(&cid)?);
                }
                let f = guard.as_mut().unwrap();
                send_activity(f, act, new_nonce())
            })
            .await;
            match res {
                Ok(Ok(())) => {
                    if activity.is_none() {
                        cleared = true;
                    }
                }
                Ok(Err(e)) => {
                    tracing::debug!("discord rp: {e}");
                    let conn3 = conn.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        *conn3.lock().unwrap() = None;
                    })
                    .await;
                    cleared = false;
                }
                Err(_) => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> Track {
        let mut t = Track::new("src://local/t1.flac".into(), "local".into());
        t.id = "t1".into();
        t.title = "Titre".into();
        t.artist = "Artiste".into();
        t.album = "Album".into();
        t.duration_secs = Some(200.0);
        t
    }

    #[test]
    fn frame_roundtrip() {
        let payload = r#"{"cmd":"SET_ACTIVITY"}"#;
        let f = encode_frame(OP_FRAME, payload);
        assert_eq!(&f[0..4], &1u32.to_le_bytes());
        assert_eq!(&f[4..8], &(payload.len() as u32).to_le_bytes());
        let (op, payload) = decode_frame(&f).unwrap();
        assert_eq!(op, OP_FRAME);
        assert_eq!(payload, r#"{"cmd":"SET_ACTIVITY"}"#);
    }

    #[test]
    fn decode_rejects_short_or_big() {
        assert!(decode_frame(&[0u8; 4]).is_none());
        let mut big = vec![0u8; 8];
        big[4..8].copy_from_slice(&((MAX_FRAME as u32) + 1).to_le_bytes());
        assert!(decode_frame(&big).is_none());
    }

    #[test]
    fn activity_fields_and_end() {
        let a = build_activity(&track(), 1000);
        assert_eq!(a["details"], "Titre");
        assert_eq!(a["state"], "Artiste — Album");
        assert_eq!(a["type"], 2);
        assert_eq!(a["timestamps"]["start"], 1000);
        assert_eq!(a["timestamps"]["end"], 1200);
    }

    #[test]
    fn activity_truncates_long_fields() {
        let mut t = track();
        t.title = "x".repeat(300);
        let a = build_activity(&t, 0);
        assert_eq!(a["details"].as_str().unwrap().chars().count(), MAX_FIELD);
    }

    #[test]
    fn activity_without_duration_has_no_end() {
        let mut t = track();
        t.duration_secs = None;
        let a = build_activity(&t, 5);
        assert!(a["timestamps"].get("end").is_none());
    }

    #[test]
    fn pipe_paths_cover_ten_sockets_per_dir() {
        let paths = ipc_pipe_paths();
        // 10 sockets par répertoire candidat (XDG_RUNTIME_DIR, TMPDIR, /tmp…)
        assert!(!paths.is_empty());
        assert_eq!(paths.len() % 10, 0);
        assert!(paths
            .iter()
            .all(|p| p.to_string_lossy().contains("discord-ipc-")));
        assert!(paths
            .iter()
            .any(|p| p.to_string_lossy().contains("discord-ipc-0")));
        assert!(paths
            .iter()
            .any(|p| p.to_string_lossy().contains("discord-ipc-9")));
    }
}
