//! YouTube source — #87: audio search + playback via `yt-dlp` (external binary:
//! env `AURIS_YTDLP`, else `<AURIS_DATA_DIR>/bin/yt-dlp` installed from settings
//! #200, else `yt-dlp` on the PATH). Works without a Google account for public
//! content (search `ytsearch:`, stream `bestaudio`).
//!
//! - Search: `search/<q>` -> YouTube Music search URL when `music_only`
//!   (audio tracks only, #316), else `ytsearch25:<q>`; both listed with
//!   `yt-dlp --flat-playlist --print …`
//! - Root: `yt-dlp --flat-playlist … <root target>` — `AURIS_YT_ROOT` env var
//!   (any yt-dlp URL or `ytsearchN:<q>`), otherwise a YouTube Music search
//!   when `music_only` (#316: audio tracks, no "Music Video"), else
//!   `ytsearch25:…` (#247: `https://www.youtube.com/feed/trending` is dead for
//!   yt-dlp, it redirects
//!   to the home page)
//! - Direct URL: `url/<percent-encoded yt-dlp target>` (channel, playlist…)
//! - Playback: `video/<id>` -> `yt-dlp -f <quality> --print … <watch_url>` ->
//!   googlevideo URL opened through the seekable HTTP reader (#316: quality is
//!   configurable per source, "auto" = bestaudio, itag number falls back to
//!   bestaudio; live entries are filtered out of listings).

mod links;
mod listing;

use std::sync::Arc;

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, Result, Source, SourceKind};

use links::LinkCache;
use listing::list_sync;
pub(crate) use listing::search_sync;
pub use listing::{encode_query, parse_line, root_target, search_target};

use crate::{SeekRead, SourceBackend, http::HttpSource};

const WATCH: &str = "https://www.youtube.com/watch?v=";

/// yt-dlp print format for playback (`open`): format id + extension + direct URL.
const OPEN_PRINT_FMT: &str = "%(format_id)s|%(ext)s|%(url)s";

/// Audio-only yt-dlp selector (#832): m4a, then webm, then any audio stream.
/// No `/best` fallback: it could pick a video format.
const AUDIO_SELECTOR: &str = "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio";

/// Translates the configured `quality` into a yt-dlp `-f` selector (#316):
/// "auto"/empty -> [`AUDIO_SELECTOR`], a bare itag ("140", "251"…) ->
/// `<itag>/` + [`AUDIO_SELECTOR`] (fallbacks if the preferred format is
/// unavailable), anything else is passed through as a raw yt-dlp selector.
pub fn format_selector(quality: &str) -> String {
    let q = quality.trim();
    if q.is_empty() || q == "auto" {
        return AUDIO_SELECTOR.to_string();
    }
    if q.chars().all(|c| c.is_ascii_digit()) {
        return format!("{q}/{AUDIO_SELECTOR}");
    }
    q.to_string()
}

/// Auto-generated "mix"/radio ids (RD…, VLRD…, OLAK…) are not playable as
/// single watch URLs — yt-dlp answers "This video is unavailable" on every
/// player_client (#563). Detected upfront for a clear error message.
pub fn is_mix_id(video_id: &str) -> bool {
    video_id.starts_with("VLRD") || video_id.starts_with("RD") || video_id.starts_with("OLAK")
}

/// yt-dlp args for `open`, one attempt with the default player client: the
/// `android,tv,web_safari` retry of #563 always failed (bot-check or DRM,
/// measured in #832) and doubled the extractions that trip the bot-check.
pub fn open_args(video_id: &str, selector: &str) -> Vec<String> {
    let mut args = vec!["--no-warnings".to_string(), "--no-playlist".to_string()];
    args.extend([
        "-f".to_string(),
        selector.to_string(),
        "--print".to_string(),
        OPEN_PRINT_FMT.to_string(),
        format!("{WATCH}{video_id}"),
    ]);
    args
}

fn ytdlp_path() -> Result<String> {
    if let Ok(p) = std::env::var("AURIS_YTDLP")
        && !p.trim().is_empty()
    {
        return Ok(p.trim().to_string());
    }
    // Binary managed by Auris, installed from settings (#200) into
    // `<data_dir>/bin/yt-dlp[.exe]` (AURIS_DATA_DIR exported at startup).
    if let Ok(dir) = std::env::var("AURIS_DATA_DIR") {
        let bin = if cfg!(windows) {
            "yt-dlp.exe"
        } else {
            "yt-dlp"
        };
        let managed = std::path::Path::new(&dir).join("bin").join(bin);
        if managed.is_file() {
            return Ok(managed.display().to_string());
        }
    }
    Ok(if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
    .to_string())
}

fn missing_ytdlp(cmd: &str, err: &std::io::Error) -> AurisError {
    AurisError::other(format!(
        "YouTube: binaire yt-dlp introuvable ({cmd}: {err}) — installez-le \
         (https://github.com/yt-dlp/yt-dlp) ou renseignez AURIS_YTDLP=/chemin/yt-dlp"
    ))
}

fn run_ytdlp(args: &[&str]) -> Result<String> {
    let cmd = ytdlp_path()?;
    let out = std::process::Command::new(&cmd)
        // UTF-8 whatever the console code page: Windows gets cp1252 otherwise,
        // which turns every accented title into U+FFFD
        .args(["--encoding", "utf-8"])
        .args(args)
        .output()
        .map_err(|e| missing_ytdlp(&cmd, &e))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        return Err(AurisError::other(format!(
            "yt-dlp {:?} a échoué ({}): {}",
            args.last().copied().unwrap_or(""),
            out.status,
            msg.lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(200)
                .collect::<String>()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Video id of a `video/<id>` path.
fn video_id_of(rel_path: &str) -> Result<String> {
    rel_path
        .trim_matches('/')
        .strip_prefix("video/")
        .map(str::to_string)
        .ok_or_else(|| AurisError::InvalidUri(rel_path.to_string()))
}

/// Direct googlevideo URL of a video: one yt-dlp extraction.
fn resolve_link(video_id: &str, selector: &str) -> Result<String> {
    // auto-generated mixes are never playable as a watch URL (#563)
    if is_mix_id(video_id) {
        return Err(AurisError::InvalidUri(format!(
            "youtube: les « mix » auto-générés ({video_id}) ne sont pas lisibles directement — recherchez le titre exact"
        )));
    }
    let args = open_args(video_id, selector);
    let refs: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
    let out = run_ytdlp(&refs)?;
    let line = out
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .ok_or_else(|| AurisError::other("yt-dlp: aucune URL pour ce format"))?;
    let mut parts = line.splitn(3, '|');
    let format_id = parts.next().unwrap_or("").trim();
    let ext = parts.next().unwrap_or("").trim();
    let url = parts
        .next()
        .map(str::trim)
        .filter(|u| u.starts_with("http"))
        .ok_or_else(|| AurisError::other("yt-dlp: champ url vide"))?;
    tracing::info!("youtube: lien résolu {video_id} format {format_id} ({ext}) via {selector}");
    Ok(url.to_string())
}

/// YouTube source: configurable root listing + ytsearch search + bestaudio
/// playback via yt-dlp.
pub struct YoutubeSource {
    source: Source,
    http: Arc<HttpSource>,
    /// Resolved googlevideo links, reused until they expire (#832).
    links: Arc<LinkCache>,
    /// yt-dlp format selector from the source config (#316).
    quality: String,
    /// YouTube Music search (audio tracks) vs web search (#316).
    music_only: bool,
}

impl YoutubeSource {
    pub fn new(source: Source) -> Result<Self> {
        let (quality, music_only) = match &source.kind {
            SourceKind::Youtube {
                quality,
                music_only,
            } => (quality.clone(), *music_only),
            _ => return Err(AurisError::other("source non youtube")),
        };
        let http = Arc::new(HttpSource::new(Source {
            id: format!("{}-http", source.id),
            name: format!("{}-http", source.name),
            kind: SourceKind::Http { base_url: None },
            enabled: true,
        })?);
        Ok(YoutubeSource {
            source,
            http,
            links: Arc::default(),
            quality,
            music_only,
        })
    }
}

#[async_trait]
impl SourceBackend for YoutubeSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        let src_id = self.source.id.clone();
        let rel = rel_path.to_string();
        let music_only = self.music_only;
        tokio::task::spawn_blocking(move || list_sync(&src_id, &rel, music_only))
            .await
            .map_err(|e| AurisError::other(format!("youtube list (join): {e}")))?
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        let video_id = video_id_of(rel_path)?;
        let (links, http) = (self.links.clone(), self.http.clone());
        let selector = format_selector(&self.quality);
        let file = tokio::task::spawn_blocking(move || {
            links.open_link(
                &video_id,
                || resolve_link(&video_id, &selector),
                |url| http.open_url(url),
            )
        })
        .await
        .map_err(|e| AurisError::other(format!("youtube open (join): {e}")))??;
        Ok(Box::new(file))
    }

    async fn prepare(&self, rel_path: &str) -> Result<()> {
        let video_id = video_id_of(rel_path)?;
        let links = self.links.clone();
        let selector = format_selector(&self.quality);
        tokio::task::spawn_blocking(move || {
            links
                .get_or_resolve(&video_id, std::time::SystemTime::now(), || {
                    resolve_link(&video_id, &selector)
                })
                .map(drop)
        })
        .await
        .map_err(|e| AurisError::other(format!("youtube prepare (join): {e}")))?
    }

    async fn search(&self, query: &str) -> Result<Vec<BrowseEntry>> {
        let src_id = self.source.id.clone();
        let q = query.to_string();
        let music_only = self.music_only;
        tokio::task::spawn_blocking(move || search_sync(&src_id, &q, music_only))
            .await
            .map_err(|e| AurisError::other(format!("youtube search (join): {e}")))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Edition 2024: `std::env::set_var`/`remove_var` are unsafe.
    pub(super) fn env_set(k: &str, v: &str) {
        unsafe { std::env::set_var(k, v) }
    }
    pub(super) fn env_remove(k: &str) {
        unsafe { std::env::remove_var(k) }
    }

    #[test]
    fn format_selector_audio_only_832() {
        // audio only: the `/best` fallback could pick a video format (#832)
        assert_eq!(format_selector("auto"), AUDIO_SELECTOR);
        assert_eq!(format_selector("  "), AUDIO_SELECTOR);
        assert_eq!(
            AUDIO_SELECTOR,
            "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio"
        );
        assert_eq!(format_selector("251"), format!("251/{AUDIO_SELECTOR}"));
        assert_eq!(format_selector("bestaudio[ext=m4a]"), "bestaudio[ext=m4a]");
    }

    #[test]
    fn mix_ids_detectes_563() {
        assert!(is_mix_id("VLRDCLAK5uy_ICFjzt1Af9IyPN5XBWuTKuLZrgFE08xU"));
        assert!(is_mix_id("RDdQw4w9WgXcQ"));
        assert!(is_mix_id("OLAK5uy_abc123"));
        assert!(!is_mix_id("dQw4w9WgXcQ"));
        assert!(!is_mix_id("fa5IWHDbftI"));
    }

    #[test]
    fn open_args_single_attempt_without_player_client_832() {
        // the android,tv,web_safari retry always failed (bot-check or DRM,
        // measured in #832) and doubled the extractions: one attempt only
        let a = open_args("dQw4w9WgXcQ", AUDIO_SELECTOR);
        assert!(!a.iter().any(|x| x.contains("player_client")), "{a:?}");
        assert!(!a.iter().any(|x| x == "--extractor-args"), "{a:?}");
        assert!(a.contains(&AUDIO_SELECTOR.to_string()));
        assert_eq!(
            a.last().map(String::as_str),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        );
    }

    #[test]
    fn source_kind_serde() {
        let src: Source =
            serde_json::from_str(r#"{"id":"y","name":"YouTube","enabled":true,"kind":"youtube"}"#)
                .unwrap();
        assert!(matches!(src.kind, SourceKind::Youtube { .. }));
        let s = serde_json::to_string(&src).unwrap();
        assert!(s.contains(r#""kind":"youtube""#), "{s}");
    }

    #[test]
    fn binaire_absent_message_clair() {
        // force a nonexistent path
        env_set("AURIS_YTDLP", "/chemin/inexistant/yt-dlp-xyz");
        let err = run_ytdlp(&["--version"]).unwrap_err().to_string();
        env_remove("AURIS_YTDLP");
        assert!(err.contains("yt-dlp introuvable"), "{err}");
        assert!(err.contains("AURIS_YTDLP"), "{err}");
    }
}
