//! Music sources: local, USB, SMB (NAS), HTTP, UPnP/DLNA, webradios.

pub mod archive;
pub(crate) mod cache;
pub mod deezer;
mod deezer_match;
mod folder;
pub mod http;
pub mod http_raw;
pub mod jamendo;
pub mod linein;
pub mod live;
pub mod local;
pub mod lrclib;
pub mod manager;
mod new_file;
pub mod oauth;
pub mod qobuz;
pub mod radio;
mod redirect;
mod request_error;
pub mod smb;
pub mod spotify;
pub mod spotify_link;
pub mod spotify_match;
pub mod spotify_probe;
mod spotify_web;
pub(crate) mod stream_cache;
pub mod tailscale;
#[cfg(test)]
mod test_env;
#[cfg(test)]
mod test_hang;
#[cfg(test)]
mod test_log;
#[cfg(test)]
mod test_script;
pub mod tidal;
pub mod transfer;
pub mod upnp;
pub mod usb;
pub mod youtube;
pub mod ytdlp;
pub mod ziparch;

pub use folder::{entry_is_dir, folder_answers, on_folder};
pub use live::{LiveStream, open_live, radio_title};
pub use manager::SourcesManager;
pub use redirect::redirect_policy;
pub use request_error::{get_error, status_error};
pub use transfer::CopyReport;
pub use usb::{MountInfo, discover_removable};

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, Result, contain};
use std::io::{Read, Seek};
use std::path::PathBuf;

/// Runs blocking work (disk, network) on tokio's blocking threads. A panic in
/// it is an error for the caller, who has to be waiting for the answer: it does
/// not stop Auris (#1129).
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(move || contain(f))
        .await
        .unwrap_or(Err(AurisError::Internal))
}

/// Seekable binary stream (implements Read + Seek + Send + Sync).
pub trait SeekRead: Read + Seek + Send + Sync {
    /// Downcast to read stream-specific info (e.g. raw PCM spec
    /// of a line-in capture, #75).
    fn as_any(&self) -> &dyn std::any::Any;
}
impl<T: Read + Seek + Send + Sync + 'static> SeekRead for T {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Creates a source URI: `src://<source_id>/<relative path>`.
pub fn make_uri(source_id: &str, rel_path: &str) -> String {
    format!("src://{}/{}", source_id, rel_path.trim_start_matches('/'))
}

/// Decodes percent-encoding (`%20` -> space, etc.). Pure Rust, no dependency.
/// A `%` not followed by two hex digits is kept as-is.
pub fn percent_decode(s: &str) -> String {
    fn hex_val(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        // work on bytes: a '%' followed by a UTF-8 continuation byte
        // must not panic (do not slice the &str here)
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex_val(b[i + 1]), hex_val(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    // rebuilt as lossy UTF-8: an invalid byte becomes U+FFFD
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses a `src://<source_id>/<path>` URI (the path is percent-decoded,
/// so `Black%20Sabbath` and `Black Sabbath` designate the same folder).
/// `src://<id>` without a slash = source root (empty path).
pub fn parse_src_uri(uri: &str) -> Option<(String, String)> {
    let rest = uri.strip_prefix("src://")?;
    match rest.split_once('/') {
        Some((id, path)) => Some((id.to_string(), percent_decode(path))),
        None if !rest.is_empty() => Some((rest.to_string(), String::new())),
        None => None,
    }
}

pub fn is_src_uri(uri: &str) -> bool {
    uri.starts_with("src://")
}

pub fn is_http_uri(uri: &str) -> bool {
    uri.starts_with("http://") || uri.starts_with("https://")
}

/// Resolved reference of a playback URI.
#[derive(Debug, Clone)]
pub enum UriRef {
    /// File in a configured source.
    Src { source_id: String, path: String },
    /// URL HTTP(S) directe.
    Http(String),
}

pub fn resolve_uri(uri: &str) -> Result<UriRef> {
    if let Some((id, path)) = parse_src_uri(uri) {
        return Ok(UriRef::Src {
            source_id: id,
            path,
        });
    }
    if is_http_uri(uri) {
        return Ok(UriRef::Http(uri.to_string()));
    }
    Err(auris_core::AurisError::InvalidUri(auris_core::public_link(
        uri,
    )))
}

/// Backend of a source: listing + opening + (optional) writing.
#[async_trait]
pub trait SourceBackend: Send + Sync {
    fn source(&self) -> &auris_core::Source;
    /// Lists a folder relative to the source root ("" = root).
    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>>;
    /// Opens a file relative to the source root.
    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>>;
    /// Absolute local path of the file, if the source is a local/USB mount
    /// (`None` for SMB/HTTP/UPnP/radio). Used by the ffmpeg fallback: with a path,
    /// `ffmpeg -ss <s> -i <path>` seeks natively in the container (#54);
    /// without a path, the stream is piped and seek re-decodes from the start.
    fn local_path(&self, _rel_path: &str) -> Option<PathBuf> {
        None
    }
    /// Resolves ahead what `open` needs (a YouTube link…) without opening
    /// the track: the next track is prepared while the current one plays
    /// (#832). Default: nothing to prepare.
    async fn prepare(&self, _rel_path: &str) -> Result<()> {
        Ok(())
    }
    /// File size, if known.
    async fn size(&self, _rel_path: &str) -> Result<Option<u64>> {
        Ok(None)
    }
    /// Direct `stat` of a relative path (e.g. UPnP object_id, where listing
    /// the parent + match by name is not enough). `Ok(None)` = not supported,
    /// the manager falls back to listing the parent.
    async fn stat(&self, _rel_path: &str) -> Result<Option<BrowseEntry>> {
        Ok(None)
    }
    /// Global search in the source (Qobuz, etc.). By default: nothing.
    async fn search(&self, _query: &str) -> Result<Vec<BrowseEntry>> {
        Ok(vec![])
    }
    /// Search with source-specific `(key, value)` filters (archive.org #755);
    /// sources without filters ignore them.
    async fn search_filtered(
        &self,
        query: &str,
        _filters: &[(String, String)],
    ) -> Result<Vec<BrowseEntry>> {
        self.search(query).await
    }

    /// #538 — test-playback probe: resolve the playable stream URL of a track
    /// without opening it (Qobuz « Tester la lecture » button). Default:
    /// not supported by this source.
    async fn test_track(
        &self,
        _track_id: &str,
    ) -> Result<(String, Option<auris_core::AudioFormat>)> {
        Err(AurisError::other(
            "test de lecture non supporté par cette source",
        ))
    }

    /// Direct cover-image URL for a relative path (e.g. an archive.org item
    /// thumbnail), so the UI does not trigger one metadata probe per entry
    /// when rendering a list (#246). Default: none.
    fn cover_url(&self, _rel_path: &str) -> Option<String> {
        None
    }

    /// Browse keeps non-audio, non-dir entries (e.g. Qobuz magazine
    /// articles, #510): they are displayed but not playable. Default:
    /// filtered out of the browse listing.
    fn browse_keeps_non_audio(&self) -> bool {
        false
    }

    // ---------- writing (import / copy to the source) ----------

    /// Does the source accept writing (copy to this source)?
    fn writable(&self) -> bool {
        false
    }
    /// Creates a directory (and its parents) relative to the root.
    async fn mkdir_p(&self, _rel_path: &str) -> Result<()> {
        Err(AurisError::other("source en lecture seule"))
    }
    /// Writes a file (overwrite) from a stream. Parents must exist.
    async fn put(
        &self,
        _rel_path: &str,
        _reader: Box<dyn std::io::Read + Send>,
        _size: Option<u64>,
    ) -> Result<u64> {
        Err(AurisError::other("source en lecture seule"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decode_basique() {
        assert_eq!(percent_decode("Black%20Sabbath"), "Black Sabbath");
        assert_eq!(percent_decode("100%25.flac"), "100%.flac");
        assert_eq!(percent_decode("100%.flac"), "100%.flac"); // non-hex % kept as-is
        assert_eq!(percent_decode("caf%C3%A9"), "café");
        assert_eq!(percent_decode("rien"), "rien");
        assert_eq!(percent_decode("%2Fetc"), "/etc");
    }

    #[test]
    fn parse_src_uri_decode_le_chemin() {
        let (id, p) = parse_src_uri("src://nas/1970/Black%20Sabbath").unwrap();
        assert_eq!(id, "nas");
        assert_eq!(p, "1970/Black Sabbath");
        // a raw space works too
        let (_, p2) = parse_src_uri("src://nas/1970/Black Sabbath").unwrap();
        assert_eq!(p2, "1970/Black Sabbath");
        assert!(parse_src_uri("http://x/y").is_none());
        // source root: src://id without slash = empty path
        let (id, p3) = parse_src_uri("src://nas").unwrap();
        assert_eq!(id, "nas");
        assert_eq!(p3, "");
        assert!(parse_src_uri("src://").is_none());
    }
}
