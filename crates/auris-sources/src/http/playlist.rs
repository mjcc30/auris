//! m3u/m3u8 playlists: fetching and parsing.

use std::time::Duration;

use auris_core::{AurisError, BrowseEntry, Result};

/// Parses an m3u/m3u8 playlist body into navigation entries. Pure function
/// (fuzzed in `fuzz/`). `base_dir` = URL of the playlist's folder, to
/// resolve relative paths.
pub fn parse_m3u(body: &str, base_dir: &str) -> Vec<BrowseEntry> {
    let mut out = Vec::new();
    let mut extinf: Option<String> = None;
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            extinf = rest.split(',').nth(1).map(|s| s.trim().to_string());
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let abs = if line.starts_with("http://") || line.starts_with("https://") {
            line.to_string()
        } else {
            format!("{}/{}", base_dir, line.trim_start_matches('/'))
        };
        let name = extinf.take().unwrap_or_else(|| {
            abs.rsplit('/')
                .next()
                .unwrap_or(&abs)
                .split('?')
                .next()
                .unwrap_or(&abs)
                .to_string()
        });
        out.push(BrowseEntry {
            name,
            uri: abs,
            is_dir: false,
            size: None,
            format: None,
            is_audio: true,
            meta: None,
        });
    }
    out
}

pub(super) async fn fetch_text(url: &str) -> Result<String> {
    let url = auris_core::check_fetch_url(url)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(crate::redirect_policy())
        .build()
        .map_err(|e| AurisError::Network(e.to_string()))?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| AurisError::Network(format!("GET {url}: {e}")))?;
    if !resp.status().is_success() {
        return Err(AurisError::Network(format!(
            "GET {url}: HTTP {}",
            resp.status()
        )));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| AurisError::Network(e.to_string()))?;
    Ok(String::from_utf8_lossy(&bytes).to_string())
}

pub fn is_playlist_url(url: &str) -> bool {
    url.to_lowercase().contains(".m3u")
}
