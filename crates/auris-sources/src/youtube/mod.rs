//! YouTube source — #87: audio search + playback via `yt-dlp` (external binary:
//! env `AURIS_YTDLP`, else `<AURIS_DATA_DIR>/bin/yt-dlp` installed from settings
//! #200, else `yt-dlp` on the PATH; #832: if none is found at the first YouTube
//! need, the managed install runs itself, one at a time, and the track waits).
//! Works without a Google account for public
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
use auris_core::{AurisError, BrowseEntry, Result, Source, SourceKind, public_link};

use links::{LinkCache, open_whole};
use listing::list_sync;
pub(crate) use listing::search_sync;
pub use listing::{encode_query, parse_line, root_target, search_target};

use crate::manager::prepare::{cancel_flag, check_wanted};
use crate::{SeekRead, SourceBackend, http::HttpSource};

const WATCH: &str = "https://www.youtube.com/watch?v=";

/// yt-dlp print format for playback (`open`): format id + extension + direct URL.
const OPEN_PRINT_FMT: &str = "%(format_id)s|%(ext)s|%(url)s";

/// Audio-only yt-dlp selector (#832): m4a, then webm, then any audio stream.
/// No `/best` fallback: it could pick a video format.
const AUDIO_SELECTOR: &str = "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio";

/// Translates the configured `quality` into a yt-dlp `-f` selector (#316):
/// "auto"/empty -> `AUDIO_SELECTOR`, a bare itag ("140", "251"…) ->
/// `<itag>/` + `AUDIO_SELECTOR` (fallbacks if the preferred format is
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

/// `AURIS_YTDLP` override, when set and non-empty.
fn env_override() -> Option<String> {
    std::env::var("AURIS_YTDLP")
        .ok()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
}

fn ytdlp_path() -> Result<String> {
    if let Some(p) = env_override() {
        return Ok(p);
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

fn spawn_ytdlp(cmd: &str, args: &[&str]) -> std::io::Result<std::process::Output> {
    std::process::Command::new(cmd)
        // UTF-8 whatever the console code page: Windows gets cp1252 otherwise,
        // which turns every accented title into U+FFFD
        .args(["--encoding", "utf-8"])
        .args(args)
        .output()
}

/// First line of what yt-dlp wrote on stderr. A link quoted there loses its
/// private parts: a stream link holds the listener's address (#1039).
fn first_line(stderr: &str) -> String {
    let line = stderr.lines().next().unwrap_or("");
    let words = line.split(' ').map(|w| {
        if w.contains('=') || w.contains("://") {
            public_link(w)
        } else {
            w.to_string()
        }
    });
    let line = words.collect::<Vec<_>>().join(" ");
    line.chars().take(200).collect()
}

fn run_ytdlp(args: &[&str]) -> Result<String> {
    // #832: without a user-pinned binary (AURIS_YTDLP), a missing yt-dlp
    // triggers the managed auto-install; the track waits inside `ensure`.
    run_ytdlp_inner(
        args,
        env_override().is_none(),
        ytdlp_path,
        crate::ytdlp::ensure_auto_installed,
    )
}

fn run_ytdlp_inner(
    args: &[&str],
    auto_install: bool,
    path: impl Fn() -> Result<String>,
    ensure: impl FnOnce() -> Result<()>,
) -> Result<String> {
    let cmd = path()?;
    let out = match spawn_ytdlp(&cmd, args) {
        Ok(out) => out,
        Err(e) if auto_install && e.kind() == std::io::ErrorKind::NotFound => {
            tracing::info!(
                "youtube: yt-dlp introuvable — installation automatique en cours, le titre attend"
            );
            ensure().map_err(|e| {
                AurisError::other(format!(
                    "yt-dlp introuvable et installation automatique échouée ({e}) — \
                     installez-le depuis les Réglages ou renseignez AURIS_YTDLP=/chemin/yt-dlp"
                ))
            })?;
            let cmd = path()?;
            spawn_ytdlp(&cmd, args).map_err(|e| missing_ytdlp(&cmd, &e))?
        }
        Err(e) => return Err(missing_ytdlp(&cmd, &e)),
    };
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        return Err(AurisError::other(format!(
            "yt-dlp {:?} a échoué ({}): {}",
            args.last().copied().unwrap_or(""),
            out.status,
            first_line(&msg)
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
                |url| open_whole(&http, url),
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
        let cancelled = cancel_flag();
        tokio::task::spawn_blocking(move || {
            links
                .get_or_resolve(&video_id, std::time::SystemTime::now(), || {
                    // may have waited behind another extraction (#869)
                    check_wanted(&cancelled)?;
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
    use crate::test_env::TestEnv;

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
    fn a_ytdlp_error_keeps_the_stream_link_private_1039() {
        assert_eq!(
            first_line("ERROR: [youtube] id: https://cdn/play?ip=1&sig=S refused?\nmore"),
            "ERROR: [youtube] id: https://cdn/play refused?"
        );
        assert_eq!(
            first_line("ERROR: 'https://m.googlevideo.com/api/ip/198.51.100.7/a' refused"),
            "ERROR: 'https://m.googlevideo.com/api/… refused"
        );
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
        let mut env = TestEnv::lock();
        // force a nonexistent path
        env.set("AURIS_YTDLP", "/chemin/inexistant/yt-dlp-xyz");
        let err = run_ytdlp(&["--version"]).unwrap_err().to_string();
        assert!(err.contains("yt-dlp introuvable"), "{err}");
        assert!(err.contains("AURIS_YTDLP"), "{err}");
    }

    /// Writes a fake yt-dlp script answering any invocation with a marker line.
    /// On Unix a child writes it: a program started meanwhile by another test
    /// would inherit the file open for writing, and running the script then
    /// fails with "Text file busy" (#938).
    fn write_fake_ytdlp(path: &std::path::Path) {
        #[cfg(windows)]
        std::fs::write(path, "@echo off\r\necho FAKE-YTDLP %*\r\n").unwrap();
        #[cfg(unix)]
        {
            let write = r##"printf '#!/bin/sh\necho FAKE-YTDLP "$@"\n' > "$0" && chmod 755 "$0""##;
            let written = std::process::Command::new("/bin/sh")
                .args(["-c", write])
                .arg(path)
                .status()
                .unwrap();
            assert!(written.success(), "{written}");
        }
    }

    #[test]
    fn binaire_absent_installe_puis_reessaie_832() {
        let dir = std::env::temp_dir().join(format!("auris-ytdlp-flow-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join(if cfg!(windows) {
            "fake-ytdlp.bat"
        } else {
            "fake-ytdlp.sh"
        });
        let absent = dir.join("absent-ytdlp");
        let path_calls = std::cell::Cell::new(0);
        let path = || {
            path_calls.set(path_calls.get() + 1);
            if path_calls.get() == 1 {
                Ok(absent.display().to_string())
            } else {
                Ok(fake.display().to_string())
            }
        };
        let ensures = std::cell::Cell::new(0);
        let ensure = || {
            ensures.set(ensures.get() + 1);
            write_fake_ytdlp(&fake);
            Ok(())
        };
        let out = run_ytdlp_inner(&["--version"], true, path, ensure).unwrap();
        assert!(out.contains("FAKE-YTDLP"), "{out}");
        assert_eq!(ensures.get(), 1, "une seule installation automatique");
        assert_eq!(
            path_calls.get(),
            2,
            "le chemin est résolu à nouveau après l'installation"
        );
    }

    #[test]
    fn echec_installation_automatique_message_explicite_832() {
        let ensures = std::cell::Cell::new(0);
        let ensure = || {
            ensures.set(ensures.get() + 1);
            Err(AurisError::other("réseau coupé"))
        };
        let err = run_ytdlp_inner(
            &["--version"],
            true,
            || Ok("/inexistant/yt-dlp".to_string()),
            ensure,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("installation automatique échouée"), "{err}");
        assert!(err.contains("réseau coupé"), "{err}");
        assert!(err.contains("AURIS_YTDLP"), "{err}");
        assert_eq!(ensures.get(), 1);
    }

    #[test]
    fn binaire_epingle_ne_declenche_jamais_l_installation_832() {
        // AURIS_YTDLP set (auto_install = false): clear "introuvable" error,
        // no install attempt.
        let ensures = std::cell::Cell::new(0);
        let ensure = || {
            ensures.set(ensures.get() + 1);
            Ok(())
        };
        let err = run_ytdlp_inner(
            &["--version"],
            false,
            || Ok("/inexistant/yt-dlp".to_string()),
            ensure,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("yt-dlp introuvable"), "{err}");
        assert_eq!(ensures.get(), 0);
    }
}
