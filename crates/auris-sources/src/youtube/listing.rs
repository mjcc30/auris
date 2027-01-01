//! YouTube listings (#87): search and browse targets of yt-dlp, and the
//! `--print` lines it gives back for them.

use std::time::Duration;

use auris_core::{AurisError, BrowseEntry, EntryMeta, Result};

use super::{TRACK_LIMIT, run_ytdlp};
use crate::make_uri;

/// Longest listing of a playlist or a channel (#1170): 23 s for 1,830 videos on
/// a PC, much more on a small machine. No track to play waits for it.
const LIST_LIMIT: Duration = Duration::from_secs(600);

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
    // yt-dlp prints NA for a missing field: no « NA — titre » (#833)
    let uploader = match parts.next().unwrap_or("").trim() {
        "" | "NA" => "",
        u => u,
    };
    let dur = parts.next().unwrap_or("").trim();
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
        // duration only (Spotify matching, #582): empty title and artist keep
        // the display name on the played track
        meta: dur.parse().ok().map(|secs| EntryMeta {
            duration_secs: Some(secs),
            ..EntryMeta::default()
        }),
    })
}

/// The thumbnail of a `video/<id>` path (#1138): its address is made of the
/// id, nothing is asked. `hqdefault` (480 × 360) is there for every video.
pub(super) fn thumbnail(rel_path: &str) -> Option<String> {
    let id = rel_path.trim_matches('/').strip_prefix("video/")?;
    let plain = !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    plain.then(|| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))
}

fn entries_from_ytdlp(src_id: &str, out: &str) -> Vec<BrowseEntry> {
    out.lines().filter_map(|l| parse_line(src_id, l)).collect()
}

pub(crate) fn search_sync(src_id: &str, query: &str, music_only: bool) -> Result<Vec<BrowseEntry>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    list_target(src_id, &search_target(q, music_only), TRACK_LIMIT)
}

/// Flat-playlist listing of any yt-dlp target (URL, `ytsearchN:<q>`…).
fn list_target(src_id: &str, target: &str, limit: Duration) -> Result<Vec<BrowseEntry>> {
    let args = [
        "--no-warnings",
        "--flat-playlist",
        "--print",
        PRINT_FMT,
        target,
    ];
    let out = run_ytdlp(&args, limit)?;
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

pub(super) fn list_sync(
    src_id: &str,
    rel_path: &str,
    music_only: bool,
) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    // Root = configurable target (AURIS_YT_ROOT), ytsearch fallback — #247
    if rel.is_empty() {
        let target = root_target(music_only);
        return list_target(src_id, &target, LIST_LIMIT).map_err(|e| {
            AurisError::other(format!(
                "youtube racine: yt-dlp a échoué sur {target:?} ({e}) — \
                 définissez AURIS_YT_ROOT (URL chaîne/playlist ou ytsearch:N:<q>)"
            ))
        });
    }
    if let Some(target) = listing_target(rel, music_only) {
        return list_target(src_id, &target, LIST_LIMIT);
    }
    Err(AurisError::other(format!(
        "chemin youtube inconnu: {rel_path}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_env::TestEnv;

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
    fn parse_ligne_uploader_na_filtre_833() {
        // yt-dlp prints NA for a missing uploader: no « NA — titre » (#833)
        let e = parse_line("yt", "abc123|Titre seul|NA|300").unwrap();
        assert_eq!(e.name, "Titre seul");
        // no album is ever invented for a YouTube entry
        let m = e.meta.expect("duration known");
        assert_eq!(m.album, "");
    }

    #[test]
    fn parse_line_keeps_the_duration_582() {
        let e = parse_line("yt", "abc123|Titre|Chaîne|213").unwrap();
        let m = e.meta.expect("duration known");
        assert_eq!(m.duration_secs, Some(213.0));
        // title and artist stay empty: the played track keeps the display name
        assert_eq!((m.title.as_str(), m.artist.as_str()), ("", ""));
        assert_eq!(e.name, "Chaîne — Titre");
        assert!(
            parse_line("yt", "abc123|Titre|Chaîne|NA")
                .unwrap()
                .meta
                .is_none()
        );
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
    fn search_fails_without_ytdlp() {
        assert!(search_sync("yt", "  ", false).unwrap().is_empty());
        let mut env = TestEnv::lock();
        env.set("AURIS_YTDLP", "/chemin/inexistant/yt-dlp-xyz");
        assert!(search_sync("yt", "lofi", false).is_err());
    }

    #[test]
    fn chemin_inconnu() {
        assert!(list_sync("yt", "nimportequoi", true).is_err());
    }

    #[test]
    fn root_target_defaut_et_env() {
        let mut env = TestEnv::lock();
        // default: ytsearch fallback (#247), not the dead /feed/trending URL
        env.remove("AURIS_YT_ROOT");
        // music_only (default, #316): YouTube Music search, audio tracks only
        let t = root_target(true);
        assert!(t.starts_with("https://music.youtube.com/search?q="), "{t}");
        assert!(!t.contains("feed/trending"), "{t}");
        // music_only=false: legacy web ytsearch fallback (#247)
        let t = root_target(false);
        assert!(t.starts_with("ytsearch"), "{t}");
        assert!(!t.contains("feed/trending"), "{t}");
        // override via env
        env.set("AURIS_YT_ROOT", "https://www.youtube.com/@LofiGirl");
        assert_eq!(root_target(true), "https://www.youtube.com/@LofiGirl");
        assert_eq!(root_target(false), "https://www.youtube.com/@LofiGirl");
        env.set("AURIS_YT_ROOT", "   ");
        assert!(root_target(false).starts_with("ytsearch"));
    }

    #[test]
    fn racine_erreur_mentionne_la_cible() {
        let mut env = TestEnv::lock();
        // force a missing binary so the root browse fails fast
        env.set("AURIS_YTDLP", "/chemin/inexistant/yt-dlp-xyz");
        let err = list_sync("yt", "", true).unwrap_err().to_string();
        assert!(err.contains("music.youtube.com"), "{err}");
        assert!(err.contains("AURIS_YT_ROOT"), "{err}");
        let err = list_sync("yt", "", false).unwrap_err().to_string();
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
}
