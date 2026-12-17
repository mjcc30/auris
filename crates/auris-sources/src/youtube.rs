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

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, Result, Source, SourceKind};

use crate::{SeekRead, SourceBackend, http::HttpSource, make_uri};

const WATCH: &str = "https://www.youtube.com/watch?v=";
/// Default root-browse target on the web: a `ytsearch:` query, because
/// YouTube's `/feed/trending` page is dead for yt-dlp (redirects to the
/// home page) — #247. Mixes in "Music Video" results, so it is only used
/// when `music_only` is false.
const ROOT_QUERY: &str = "ytsearch25:trending music videos";

/// Default root-browse query on YouTube Music (#316): audio tracks only,
/// no "Music Video" entries.
const ROOT_MUSIC_QUERY: &str = "trending music";

/// Root-browse target: env `AURIS_YT_ROOT` if set (any yt-dlp URL or
/// `ytsearchN:<q>`), otherwise a YouTube Music search when `music_only`
/// (#316), else the web `ROOT_QUERY` constant.
pub fn root_target(music_only: bool) -> String {
    if let Ok(p) = std::env::var("AURIS_YT_ROOT") {
        let p = p.trim().to_string();
        if !p.is_empty() {
            return p;
        }
    }
    if music_only {
        search_target(ROOT_MUSIC_QUERY, true)
    } else {
        ROOT_QUERY.to_string()
    }
}
/// yt-dlp print format: fields separated by `|` (titles may
/// contain rare `|` — we only keep the first field as the id).
/// The 5th field is `live_status` (#316: live streams are not seekable and
/// cannot be played back as audio files — filtered out in `parse_line`).
const PRINT_FMT: &str = "%(id)s|%(title)s|%(uploader)s|%(duration)s|%(live_status)s";

/// yt-dlp print format for playback (`open`): format id + extension + direct URL.
const OPEN_PRINT_FMT: &str = "%(format_id)s|%(ext)s|%(url)s";

/// Translates the configured `quality` into a yt-dlp `-f` selector (#316):
/// "auto"/empty -> `bestaudio/best`, a bare itag ("140", "251"…) ->
/// `<itag>/bestaudio/best` (fallbacks if the preferred format is unavailable —
/// #563: bare `bestaudio` fails when only HLS/signature-gated audio remains),
/// anything else is passed through as a raw yt-dlp format selector.
pub fn format_selector(quality: &str) -> String {
    let q = quality.trim();
    if q.is_empty() || q == "auto" {
        return "bestaudio/best".to_string();
    }
    if !q.is_empty() && q.chars().all(|c| c.is_ascii_digit()) {
        return format!("{q}/bestaudio/best");
    }
    q.to_string()
}

/// Auto-generated "mix"/radio ids (RD…, VLRD…, OLAK…) are not playable as
/// single watch URLs — yt-dlp answers "This video is unavailable" on every
/// player_client (#563). Detected upfront for a clear error message.
pub fn is_mix_id(video_id: &str) -> bool {
    video_id.starts_with("VLRD") || video_id.starts_with("RD") || video_id.starts_with("OLAK")
}

/// yt-dlp args for `open` (#563): attempt 0 uses the default (web) player
/// client; attempt 1 retries with alternate clients (bot-check / format drift).
pub fn open_args(video_id: &str, selector: &str, attempt: u8) -> Vec<String> {
    let mut args = vec!["--no-warnings".to_string(), "--no-playlist".to_string()];
    if attempt >= 1 {
        args.push("--extractor-args".to_string());
        args.push("youtube:player_client=android,tv,web_safari".to_string());
    }
    args.extend([
        "-f".to_string(),
        selector.to_string(),
        "--print".to_string(),
        OPEN_PRINT_FMT.to_string(),
        format!("{WATCH}{video_id}"),
    ]);
    args
}

/// Percent-encodes a search query for a URL query component (UTF-8).
pub fn encode_query(q: &str) -> String {
    let mut out = String::with_capacity(q.len());
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// yt-dlp target for a search query (#316): YouTube Music returns audio tracks
/// (songs), web `ytsearch` mixes in "Music Video" results. Playback is
/// audio-only either way (`-f bestaudio` never fetches the video itag).
pub fn search_target(q: &str, music_only: bool) -> String {
    if music_only {
        format!("https://music.youtube.com/search?q={}", encode_query(q))
    } else {
        format!("ytsearch25:{q}")
    }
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

/// Parses a `--print` line (`PRINT_FMT`). Entries flagged `is_live` /
/// `is_upcoming` are skipped: not seekable, playback would fail (#316).
pub fn parse_line(src_id: &str, line: &str) -> Option<BrowseEntry> {
    let mut parts = line.splitn(5, '|');
    let id = parts.next()?.trim();
    if id.is_empty() || id == "NA" {
        return None;
    }
    match parts.clone().nth(3).map(str::trim) {
        Some("is_live") | Some("is_upcoming") => return None,
        _ => {}
    }
    let title = parts.next().unwrap_or("").trim();
    let uploader = parts.next().unwrap_or("").trim();
    let dur = parts.next().unwrap_or("").trim();
    let _ = dur; // BrowseEntry carries no duration; the player will read it from the stream
    let name = if uploader.is_empty() {
        title.to_string()
    } else if title.is_empty() {
        uploader.to_string()
    } else {
        format!("{uploader} — {title}")
    };
    Some(BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("video/{id}")),
        is_dir: false,
        size: None,
        format: None,
        is_audio: true,
        meta: None,
    })
}

fn entries_from_ytdlp(src_id: &str, out: &str) -> Vec<BrowseEntry> {
    out.lines().filter_map(|l| parse_line(src_id, l)).collect()
}

fn search_sync(src_id: &str, query: &str, music_only: bool) -> Result<Vec<BrowseEntry>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    list_target(src_id, &search_target(q, music_only))
}

/// Flat-playlist listing of any yt-dlp target (URL, `ytsearchN:<q>`…).
fn list_target(src_id: &str, target: &str) -> Result<Vec<BrowseEntry>> {
    let out = run_ytdlp(&[
        "--no-warnings",
        "--flat-playlist",
        "--print",
        PRINT_FMT,
        target,
    ])?;
    Ok(entries_from_ytdlp(src_id, &out))
}

/// Maps a browse path to its yt-dlp listing target: `search/<q>` becomes
/// `ytsearch25:<q>`, `url/<target>` is percent-decoded as-is (channel /
/// playlist URL) — #247. Returns None for other paths (`video/...`).
fn listing_target(rel: &str, music_only: bool) -> Option<String> {
    if let Some(q) = rel.strip_prefix("search/") {
        Some(search_target(&crate::percent_decode(q), music_only))
    } else {
        rel.strip_prefix("url/").map(crate::percent_decode)
    }
}

fn list_sync(src_id: &str, rel_path: &str, music_only: bool) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    // Root = configurable target (AURIS_YT_ROOT), ytsearch fallback — #247
    if rel.is_empty() {
        let target = root_target(music_only);
        return list_target(src_id, &target).map_err(|e| {
            AurisError::other(format!(
                "youtube racine: yt-dlp a échoué sur {target:?} ({e}) — \
                 définissez AURIS_YT_ROOT (URL chaîne/playlist ou ytsearch:N:<q>)"
            ))
        });
    }
    if let Some(target) = listing_target(rel, music_only) {
        return list_target(src_id, &target);
    }
    Err(AurisError::other(format!(
        "chemin youtube inconnu: {rel_path}"
    )))
}

/// YouTube source: configurable root listing + ytsearch search + bestaudio
/// playback via yt-dlp.
pub struct YoutubeSource {
    source: Source,
    http: HttpSource,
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
        let http = HttpSource::new(Source {
            id: format!("{}-http", source.id),
            name: format!("{}-http", source.name),
            kind: SourceKind::Http { base_url: None },
            enabled: true,
        })?;
        Ok(YoutubeSource {
            source,
            http,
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
        let rel = rel_path.trim_matches('/').to_string();
        let video_id = rel
            .strip_prefix("video/")
            .ok_or_else(|| AurisError::InvalidUri(rel_path.to_string()))?
            .to_string();
        let selector = format_selector(&self.quality);
        let url = tokio::task::spawn_blocking(move || {
            // auto-generated mixes are never playable as a watch URL (#563)
            if is_mix_id(&video_id) {
                return Err(AurisError::InvalidUri(format!(
                    "youtube: les « mix » auto-générés ({video_id}) ne sont pas lisibles directement — recherchez le titre exact"
                )));
            }
            let mut last_err: Option<AurisError> = None;
            let mut out = String::new();
            for attempt in 0..2u8 {
                let args = open_args(&video_id, &selector, attempt);
                let refs: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
                match run_ytdlp(&refs) {
                    Ok(o) => {
                        out = o;
                        break;
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            let out = match last_err {
                None => out,
                Some(_) if !out.is_empty() => out,
                Some(e) => return Err(e),
            };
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
            tracing::info!("youtube: lecture {video_id} format {format_id} ({ext}) via {selector}");
            Ok::<String, AurisError>(url.to_string())
        })
        .await
        .map_err(|e| AurisError::other(format!("youtube open (join): {e}")))??;
        Ok(Box::new(self.http.open_url(&url)?))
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
    fn env_set(k: &str, v: &str) {
        unsafe { std::env::set_var(k, v) }
    }
    fn env_remove(k: &str) {
        unsafe { std::env::remove_var(k) }
    }

    #[test]
    fn parse_ligne_complete() {
        let e = parse_line("yt", "rFZHOHl-L8A|lofi hip hop radio|Lofi Girl|NA").unwrap();
        assert!(e.is_audio);
        assert!(!e.is_dir);
        assert_eq!(e.name, "Lofi Girl — lofi hip hop radio");
        assert_eq!(e.uri, "src://yt/video/rFZHOHl-L8A");
    }

    #[test]
    fn parse_ligne_sans_uploader() {
        let e = parse_line("yt", "abc123|Titre seul||300").unwrap();
        assert_eq!(e.name, "Titre seul");
    }

    #[test]
    fn parse_ligne_invalide() {
        assert!(parse_line("yt", "").is_none());
        assert!(parse_line("yt", "NA|x|y|z").is_none());
        assert!(parse_line("yt", "   ").is_none());
    }

    #[test]
    fn entries_filtre_les_vides() {
        let out = "id1|t1|u1|100\n\nNA|x|y|z\nid2|t2||200\n";
        let v = entries_from_ytdlp("yt", out);
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].uri, "src://yt/video/id2");
    }

    #[test]
    fn format_selector_auto_a_fallback_best_563() {
        assert_eq!(format_selector("auto"), "bestaudio/best");
        assert_eq!(format_selector("  "), "bestaudio/best");
        assert_eq!(format_selector("251"), "251/bestaudio/best");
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
    fn open_args_tentative_player_client_563() {
        let a0 = open_args("dQw4w9WgXcQ", "bestaudio/best", 0);
        assert!(a0.iter().any(|a| a.contains("watch?v=dQw4w9WgXcQ")));
        assert!(!a0.iter().any(|a| a.contains("player_client")));
        let a1 = open_args("dQw4w9WgXcQ", "bestaudio/best", 1);
        assert!(
            a1.iter()
                .any(|a| a.contains("player_client=android,tv,web_safari"))
        );
        assert!(a1.contains(&"bestaudio/best".to_string()));
        assert!(a1.contains(&"https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string()));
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
    fn chemin_inconnu() {
        assert!(list_sync("yt", "nimportequoi", true).is_err());
    }

    #[test]
    fn root_target_defaut_et_env() {
        // default: ytsearch fallback (#247), not the dead /feed/trending URL
        env_remove("AURIS_YT_ROOT");
        // music_only (default, #316): YouTube Music search, audio tracks only
        let t = root_target(true);
        assert!(t.starts_with("https://music.youtube.com/search?q="), "{t}");
        assert!(!t.contains("feed/trending"), "{t}");
        // music_only=false: legacy web ytsearch fallback (#247)
        let t = root_target(false);
        assert!(t.starts_with("ytsearch"), "{t}");
        assert!(!t.contains("feed/trending"), "{t}");
        // override via env
        env_set("AURIS_YT_ROOT", "https://www.youtube.com/@LofiGirl");
        assert_eq!(root_target(true), "https://www.youtube.com/@LofiGirl");
        assert_eq!(root_target(false), "https://www.youtube.com/@LofiGirl");
        env_set("AURIS_YT_ROOT", "   ");
        assert!(root_target(false).starts_with("ytsearch"));
        env_remove("AURIS_YT_ROOT");
    }

    #[test]
    fn racine_erreur_mentionne_la_cible() {
        // force a missing binary so the root browse fails fast
        env_set("AURIS_YTDLP", "/chemin/inexistant/yt-dlp-xyz");
        let err = list_sync("yt", "", true).unwrap_err().to_string();
        assert!(err.contains("music.youtube.com"), "{err}");
        assert!(err.contains("AURIS_YT_ROOT"), "{err}");
        let err = list_sync("yt", "", false).unwrap_err().to_string();
        env_remove("AURIS_YTDLP");
        assert!(err.contains("ytsearch"), "{err}");
        assert!(err.contains("AURIS_YT_ROOT"), "{err}");
    }

    #[test]
    fn listing_target_search_et_url() {
        // music_only=false keeps the legacy web search
        assert_eq!(
            listing_target("search/lofi%20hip%20hop", false),
            Some("ytsearch25:lofi hip hop".to_string())
        );
        // music_only=true (default) searches YouTube Music — #316
        assert_eq!(
            listing_target("search/lofi%20hip%20hop", true),
            Some("https://music.youtube.com/search?q=lofi%20hip%20hop".to_string())
        );
        // direct channel/playlist URL, percent-decoded — #247
        assert_eq!(
            listing_target("url/https%3A%2F%2Fwww.youtube.com%2F%40LofiGirl", true),
            Some("https://www.youtube.com/@LofiGirl".to_string())
        );
        assert_eq!(listing_target("video/abc123", true), None);
        assert_eq!(listing_target("nimportequoi", true), None);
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
