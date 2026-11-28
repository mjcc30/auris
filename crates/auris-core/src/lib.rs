//! Types partages entre tous les composants d'Auris.

pub mod error;
pub mod lyrics;
pub mod model;
pub mod schedule;
pub mod search_semantic;
pub mod settings;
pub mod zip;

pub use error::{AurisError, Result};
pub use model::*;
pub use schedule::*;
pub use settings::*;
pub use zip::{read_zip, ZipWriter};

/// Garde-fou SSRF minimal pour les URL fournies par l'utilisateur (flux, radios,
/// podcasts, sauvegarde WebDAV) : scheme http(s) uniquement, et blocage des
/// endpoints de métadonnées cloud. Le LAN (NAS, DLNA, 192.168.x…) reste
/// autorisé : atteindre des serveurs du réseau local est le cœur du produit.
pub fn check_fetch_url(url: &str) -> Result<()> {
    let lower = url.to_ascii_lowercase();
    let Some(scheme_end) = lower.find("://") else {
        return Err(AurisError::InvalidUri(url.to_string()));
    };
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err(AurisError::InvalidUri(url.to_string()));
    }
    let authority = lower[scheme_end + 3..].split('/').next().unwrap_or("");
    // host = après l'éventuel userinfo, avant l'éventuel port
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    const HÔTES_MÉTADONNÉES: [&str; 4] = [
        "169.254.169.254", // AWS/GCP/Azure metadata
        "metadata.google.internal",
        "169.254.170.2",   // AWS ECS task metadata
        "100.100.100.200", // Alicloud metadata
    ];
    if HÔTES_MÉTADONNÉES.contains(&host) {
        return Err(AurisError::InvalidUri(format!(
            "hôte de métadonnées cloud bloqué: {host}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_fetch_url_schemes() {
        assert!(check_fetch_url("http://nas.local:8000/stream").is_ok());
        assert!(check_fetch_url("https://radio.example/x.mp3").is_ok());
        assert!(check_fetch_url("ftp://x/y").is_err());
        assert!(check_fetch_url("file:///etc/passwd").is_err());
        assert!(check_fetch_url("pas une url").is_err());
    }

    #[test]
    fn check_fetch_url_metadonnees_cloud_bloquées() {
        assert!(check_fetch_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(check_fetch_url("http://metadata.google.internal/").is_err());
        assert!(check_fetch_url("http://user:pass@169.254.169.254:80/x").is_err());
        // le LAN reste autorisé
        assert!(check_fetch_url("http://192.168.1.10:5005/x.flac").is_ok());
        assert!(check_fetch_url("http://localhost:3000/api").is_ok());
    }
}
