//! Health probe of a source (#117).

use auris_core::{AurisError, SourceHealth};

use super::SourcesManager;

/// Max duration of a source health probe (#117).
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
/// Bytes read from the playback excerpt during a probe (#117).
const PROBE_READ_BYTES: usize = 256 * 1024;

impl SourcesManager {
    /// Health probe of a source (#117): lists the root (`src://id/`), then
    /// opens the first audio file found and reads up to 256 KiB. Any
    /// error (timeout, IO) becomes a `SourceHealth { ok: false }`.
    pub async fn probe(&self, id: &str) -> SourceHealth {
        use std::io::Read as _;
        let checked_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let fail = |detail: String, latency_ms: Option<u64>| SourceHealth {
            source_id: id.to_string(),
            ok: false,
            latency_ms,
            bytes_read: None,
            detail,
            checked_at,
        };
        let src = match self.get(id) {
            Some(s) => s,
            None => return fail("source inconnue".into(), None),
        };
        if !src.enabled {
            return fail("source désactivée".into(), None);
        }
        let start = std::time::Instant::now();
        let root_uri = format!("src://{id}/");
        let entries = match tokio::time::timeout(PROBE_TIMEOUT, self.browse(&root_uri)).await {
            Err(_) => {
                return fail(
                    format!(
                        "listing racine: délai de {} s dépassé",
                        PROBE_TIMEOUT.as_secs()
                    ),
                    None,
                );
            }
            Ok(Err(e)) => return fail(format!("listing racine: {e}"), None),
            Ok(Ok(e)) => e,
        };
        let latency_ms = Some(start.elapsed().as_millis() as u64);
        let Some(audio) = entries.iter().find(|e| e.is_audio && !e.is_dir) else {
            return SourceHealth {
                source_id: id.to_string(),
                ok: true,
                latency_ms,
                bytes_read: None,
                detail: "listing OK, aucun fichier audio à la racine".into(),
                checked_at,
            };
        };
        let read = async {
            let mut reader = self.open_uri(&audio.uri).await?;
            // off the async worker: the share can hang here too (#1011)
            tokio::task::spawn_blocking(move || {
                let mut buf = vec![0u8; 64 * 1024];
                let mut total = 0u64;
                loop {
                    let n = reader.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    total += n as u64;
                    if total >= PROBE_READ_BYTES as u64 {
                        break;
                    }
                }
                Ok::<u64, AurisError>(total)
            })
            .await
            .map_err(|e| AurisError::other(e.to_string()))?
        };
        match tokio::time::timeout(PROBE_TIMEOUT, read).await {
            Err(_) => fail(
                format!(
                    "lecture extrait: délai de {} s dépassé",
                    PROBE_TIMEOUT.as_secs()
                ),
                latency_ms,
            ),
            Ok(Err(e)) => fail(format!("lecture extrait: {e}"), latency_ms),
            Ok(Ok(total)) => SourceHealth {
                source_id: id.to_string(),
                ok: true,
                latency_ms,
                bytes_read: Some(total),
                detail: format!("OK, {total} octets lus sur « {} »", audio.name),
                checked_at,
            },
        }
    }
}
