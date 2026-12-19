//! Spotify Connect source (#737): Auris shows up as a speaker in the Spotify
//! app via librespot (child process). Like `linein`, it is an input that
//! receives audio, not a catalogue to browse — the backend exposes no
//! browsable entries; the librespot lifecycle (start/stop/status) is managed
//! by the Spotify hub, which reads its configuration from this source.

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, Result, Source, SourceKind};

use crate::SourceBackend;

/// Spotify Connect source backend (#737).
///
/// No browsable catalogue: Spotify pushes audio to Auris through librespot,
/// the source only carries the librespot configuration (account, device name,
/// bitrate, backend…).
pub struct SpotifySource {
    source: Source,
}

impl SpotifySource {
    pub fn new(source: Source) -> Result<Self> {
        match &source.kind {
            SourceKind::Spotify { .. } => {
                // #737: same librespot constraints as the legacy settings (#24),
                // checked here so every add path (API, config load) validates
                // before the values reach librespot.
                if let Some(sp) = source.spotify_settings()
                    && let Err(e) = sp.validate_librespot()
                {
                    return Err(AurisError::other(e));
                }
                Ok(SpotifySource { source })
            }
            _ => Err(AurisError::other("source non spotify")),
        }
    }
}

#[async_trait]
impl SourceBackend for SpotifySource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, _rel_path: &str) -> Result<Vec<BrowseEntry>> {
        // Spotify Connect is a target, not a catalogue: nothing to browse.
        Ok(vec![])
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn crate::SeekRead>> {
        Err(AurisError::other(format!(
            "Spotify Connect ne fournit pas de catalogue à lire (src://{}/{rel_path}) : \
             la lecture vient de l'application Spotify via librespot",
            self.source.id
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spotify_source() -> Source {
        Source {
            id: "spotify".into(),
            name: "Spotify Connect".into(),
            kind: SourceKind::Spotify {
                device_name: String::new(),
                username: "user".into(),
                password: String::new(),
                credentials_path: String::new(),
                bitrate: 320,
                backend: String::new(),
                alsa_device: "default".into(),
                cache_dir: String::new(),
            },
            enabled: true,
        }
    }

    #[test]
    fn source_spotify_construit() {
        let b = SpotifySource::new(spotify_source()).unwrap();
        assert_eq!(b.source().id, "spotify");
    }

    #[test]
    fn source_non_spotify_refusee() {
        let src = Source {
            id: "x".into(),
            name: "X".into(),
            kind: SourceKind::Radio {
                url: "http://x".into(),
            },
            enabled: true,
        };
        assert!(SpotifySource::new(src).is_err());
    }

    #[test]
    fn bitrate_hors_liste_refuse_737() {
        let mut src = spotify_source();
        let SourceKind::Spotify { bitrate, .. } = &mut src.kind else {
            unreachable!()
        };
        *bitrate = 128;
        let err = SpotifySource::new(src).err().unwrap().to_string();
        assert!(err.contains("96, 160 ou 320"), "unexpected error: {err}");
    }

    #[test]
    fn device_name_trop_long_refuse_737() {
        let mut src = spotify_source();
        let SourceKind::Spotify { device_name, .. } = &mut src.kind else {
            unreachable!()
        };
        *device_name = "x".repeat(65);
        let err = SpotifySource::new(src).err().unwrap().to_string();
        assert!(err.contains("64 caractères"), "unexpected error: {err}");
    }

    #[tokio::test]
    async fn list_est_vide() {
        let b = SpotifySource::new(spotify_source()).unwrap();
        let entries = b.list("").await.unwrap();
        assert!(entries.is_empty(), "Spotify Connect n'a pas de catalogue");
    }

    #[tokio::test]
    async fn open_refuse() {
        let b = SpotifySource::new(spotify_source()).unwrap();
        assert!(b.open("track/123").await.is_err());
    }
}
