//! Types shared between all Auris components.

mod album_list;
mod app_queue;
mod bookmark;
mod browse;
mod contain;
mod control;
pub mod error;
mod event;
mod fold;
mod fs;
mod hash;
pub mod json_store;
mod link;
pub mod lyrics;
mod matching;
pub mod model;
mod music_apps;
mod playlist;
mod queue;
pub mod remote_access;
mod replay_gain;
pub mod schedule;
pub mod search_semantic;
pub mod settings;
mod sync;
mod track;
mod track_filter;
mod track_query;
mod tree;
mod user_data;
pub mod zip;

pub use album_list::{AlbumFacts, AlbumList};
pub use app_queue::AppQueue;
pub use bookmark::Bookmark;
pub use browse::{BrowseEntry, EntryMeta};
pub use contain::{abort_on_panic, contain, contain_async};
pub use control::{ReloadReport, StopReply};
pub use error::{AurisError, Result};
pub use event::WsEvent;
pub use fold::fold;
pub use fs::{create_below, require_folder, write_atomic};
pub use hash::{to_hex, verify_sha256};
pub use link::public_link;
pub use matching::{MatchCandidate, MatchChoice, MatchOverrides};
pub use model::*;
pub use music_apps::{DEFAULT_MPD_PORT, MpdError, MpdStatus, MusicApps};
pub use playlist::{Playlist, SmartField, SmartOp, SmartRule, SmartRules, SmartSort};
pub use queue::{Queue, StopAfter};
pub use replay_gain::ReplayGain;
pub use schedule::*;
pub use settings::*;
pub use sync::{MutexExt, RwLockExt};
pub use track::*;
pub use track_filter::{Compare, Field, Tag, TrackFilter};
pub use track_query::{Totals, TrackOrder, distinct_values, sort_tracks, totals, totals_by};
pub use tree::{Node, Roots, is_under, tree_key, walk};
pub use user_data::UserData;
pub use zip::{ZipWriter, read_zip};

/// Minimal SSRF guard for user-supplied URLs (streams, radios,
/// podcasts, WebDAV backup): http(s) scheme only, and cloud metadata
/// endpoints blocked. The LAN (NAS, DLNA, 192.168.x…) stays
/// allowed: reaching servers on the local network is the core of the product.
/// Returns `url` itself: send the request with it (the CodeQL model in
/// `.github/codeql/extensions` treats it as checked), and give the client
/// `auris_sources::redirect_policy` so every redirect is checked too.
pub fn check_fetch_url(url: &str) -> Result<&str> {
    let lower = url.to_ascii_lowercase();
    let Some(scheme_end) = lower.find("://") else {
        return Err(AurisError::InvalidUri(public_link(url)));
    };
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err(AurisError::InvalidUri(public_link(url)));
    }
    let authority = lower[scheme_end + 3..].split('/').next().unwrap_or("");
    // host = after any userinfo, before any port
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
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_fetch_url_schemes() {
        assert_eq!(
            check_fetch_url("http://nas.local:8000/stream").unwrap(),
            "http://nas.local:8000/stream"
        );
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
        // the LAN stays allowed
        assert!(check_fetch_url("http://192.168.1.10:5005/x.flac").is_ok());
        assert!(check_fetch_url("http://localhost:3000/api").is_ok());
    }
}
