//! Search of a Spotify track on the sources (#582), with the reasons of a
//! miss kept so the error says what happened (#832): no copy at all, a source
//! that failed, or YouTube's rate limit ("Sign in to confirm you're not a bot").

use auris_core::{
    AurisError, BrowseEntry, MatchCandidate, Result, RwLockExt, Source, SourceKind, Track,
};

use super::rules::{accepts, archive_query, rank, search_query};
use crate::SourcesManager;
use crate::manager::prepare::{cancel_flag, check_wanted};
use crate::spotify_link::SpotifyTrack;

/// Most copies offered by `GET /api/spotify/candidates`.
const MAX_CANDIDATES: usize = 5;

/// Why no copy was found: the sources searched and those whose search failed.
#[derive(Debug, Default)]
pub(super) struct Miss {
    pub(super) searched: Vec<String>,
    /// (source name, error)
    pub(super) failures: Vec<(String, String)>,
}

impl Miss {
    /// The error shown for `title`.
    pub(super) fn message(&self, title: &str) -> String {
        if self.searched.is_empty() {
            return format!(
                "« {title} » : aucune source de recherche activée (Qobuz, Tidal, archive.org ou YouTube)"
            );
        }
        if self.failures.iter().any(|(_, e)| is_rate_limited(e)) {
            return format!(
                "« {title} » : aucune copie trouvée, car YouTube limite les requêtes \
                 (bot-check « Sign in to confirm you're not a bot ») ; réessayez dans quelques minutes"
            );
        }
        if self.failures.is_empty() {
            return format!(
                "« {title} » : aucune copie trouvée sur {}",
                self.searched.join(", ")
            );
        }
        let failed: Vec<String> = self
            .failures
            .iter()
            .map(|(source, e)| format!("{source} : {e}"))
            .collect();
        format!(
            "« {title} » : aucune copie trouvée ; recherche en échec sur {}",
            failed.join(" ; ")
        )
    }
}

/// yt-dlp's answer when YouTube throttles this address.
pub(super) fn is_rate_limited(error: &str) -> bool {
    let e = error.to_lowercase();
    e.contains("sign in to confirm")
        || e.contains("not a bot")
        || e.contains("http error 429")
        || e.contains("too many requests")
}

/// Error of a copy found but not opened: the rate limit is named, since
/// searching again would not help.
pub(super) fn open_error(target: &str, error: AurisError) -> AurisError {
    if is_rate_limited(&error.to_string()) {
        let target = auris_core::public_link(target);
        AurisError::other(format!(
            "copie trouvée ({target}), mais YouTube limite les requêtes \
             (bot-check « Sign in to confirm you're not a bot ») ; réessayez dans quelques minutes"
        ))
    } else {
        error
    }
}

/// Enabled sources searched for a copy, in the configured order (#844).
pub(super) fn ranked_sources(manager: &SourcesManager) -> Vec<Source> {
    let order = manager.stream_order.read_or_recover().clone();
    let mut sources: Vec<(usize, Source)> = manager
        .list()
        .into_iter()
        .filter(|s| s.enabled)
        .filter_map(|s| rank(&s.kind, &order).map(|r| (r, s)))
        .collect();
    sources.sort_by_key(|(r, _)| *r); // stable: same kind keeps the configured order
    sources.into_iter().map(|(_, s)| s).collect()
}

/// Search results of one source for `want`.
async fn search_source(
    manager: &SourcesManager,
    source: &Source,
    want: &SpotifyTrack,
) -> Result<Vec<BrowseEntry>> {
    let id = source.id.clone();
    let joined = |e: tokio::task::JoinError| AurisError::other(format!("recherche (join): {e}"));
    match source.kind {
        // web search whatever the source setting: YouTube Music listings
        // carry neither the artist nor the duration
        SourceKind::Youtube { .. } => {
            let query = search_query(want);
            tokio::task::spawn_blocking(move || crate::youtube::search_sync(&id, &query, false))
                .await
                .map_err(joined)?
        }
        // search results are items: their files are listed
        SourceKind::Archive => {
            let query = archive_query(want);
            tokio::task::spawn_blocking(move || crate::archive::match_files_sync(&id, &query))
                .await
                .map_err(joined)?
        }
        _ => {
            let backend = manager
                .backend(&id)
                .ok_or_else(|| AurisError::SourceNotFound(id.clone()))?;
            backend.search(&search_query(want)).await
        }
    }
}

/// URI of the first copy found on Qobuz, Tidal, archive.org and YouTube, in
/// that order, or why none was.
// shortcut: one search per source, in sequence (about 2.5 s on YouTube);
// fine for the track being opened, too slow to resolve a playlist upfront.
pub(super) async fn find(
    manager: &SourcesManager,
    want: &SpotifyTrack,
) -> std::result::Result<String, Miss> {
    let mut miss = Miss::default();
    let cancelled = cancel_flag();
    for source in ranked_sources(manager) {
        miss.searched.push(source.name.clone());
        if let Err(e) = check_wanted(&cancelled) {
            miss.failures.push((source.name, e.to_string()));
            break;
        }
        match search_source(manager, &source, want).await {
            Ok(entries) => {
                if let Some(uri) = pick(want, &source.id, entries) {
                    return Ok(uri);
                }
            }
            Err(e) => {
                tracing::warn!("spotify: recherche sur {} en échec : {e}", source.name);
                miss.failures.push((source.name, e.to_string()));
            }
        }
    }
    Err(miss)
}

/// Search results of every searched source, and the failures.
pub(super) async fn search_all(
    manager: &SourcesManager,
    want: &SpotifyTrack,
) -> (Vec<(Source, Vec<BrowseEntry>)>, Miss) {
    let mut found = Vec::new();
    let mut miss = Miss::default();
    for source in ranked_sources(manager) {
        miss.searched.push(source.name.clone());
        match search_source(manager, &source, want).await {
            Ok(entries) => found.push((source, entries)),
            Err(e) => miss.failures.push((source.name, e.to_string())),
        }
    }
    (found, miss)
}

/// URI of the first playable copy among the search results of one source.
pub(super) fn pick(
    want: &SpotifyTrack,
    source_id: &str,
    entries: Vec<BrowseEntry>,
) -> Option<String> {
    entries
        .into_iter()
        .filter(|e| e.is_audio && !e.is_dir)
        .map(|e| Track::from_entry(e, source_id.to_string()))
        .find(|t| accepts(want, t))
        .map(|t| t.uri)
}

/// Copies to choose from: the chosen one, then those the matching rules
/// accept, then the others, each group in search order; at most
/// [`MAX_CANDIDATES`].
pub(super) fn candidates(
    want: &SpotifyTrack,
    found: Vec<(Source, Vec<BrowseEntry>)>,
    chosen: Option<&str>,
) -> Vec<MatchCandidate> {
    let mut list: Vec<MatchCandidate> = found
        .into_iter()
        .flat_map(|(source, entries)| {
            entries
                .into_iter()
                .filter(|e| e.is_audio && !e.is_dir)
                .map(move |e| {
                    let t = Track::from_entry(e, source.id.clone());
                    MatchCandidate {
                        source_id: source.id.clone(),
                        source_name: source.name.clone(),
                        accepted: accepts(want, &t),
                        chosen: chosen == Some(t.uri.as_str()),
                        duration_gap_secs: match (want.duration_ms, t.duration_secs) {
                            (0, _) | (_, None) => None,
                            (ms, Some(secs)) => Some((secs - ms as f64 / 1000.0).abs()),
                        },
                        duration_secs: t.duration_secs,
                        uri: t.uri,
                        title: t.title,
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect();
    list.sort_by_key(|c| (!c.chosen, !c.accepted)); // stable
    list.truncate(MAX_CANDIDATES);
    list
}

#[cfg(test)]
mod tests {
    use super::super::rules::tests::{RICK, want};
    use super::*;
    use auris_core::EntryMeta;

    const BOT: &str = "yt-dlp \"ytsearch25:Rick Astley\" a échoué (exit code: 1): \
                       ERROR: [youtube] dQw4w9WgXcQ: Sign in to confirm you’re not a bot. \
                       Use --cookies-from-browser";

    #[test]
    fn the_rate_limit_is_recognised_832() {
        assert!(is_rate_limited(BOT));
        assert!(is_rate_limited("HTTP Error 429: Too Many Requests"));
        assert!(!is_rate_limited("Video unavailable"));
        assert!(!is_rate_limited("binaire yt-dlp introuvable"));
    }

    #[test]
    fn a_miss_says_what_happened_832() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let none = Miss::default().message(RICK);
        assert!(
            none.contains("aucune source de recherche activée"),
            "{none}"
        );

        let empty = Miss {
            searched: names(&["Archive", "YouTube"]),
            failures: vec![],
        }
        .message(RICK);
        assert_eq!(
            empty,
            format!("« {RICK} » : aucune copie trouvée sur Archive, YouTube")
        );

        let limited = Miss {
            searched: names(&["Archive", "YouTube"]),
            failures: vec![("YouTube".into(), BOT.into())],
        }
        .message(RICK);
        assert!(limited.contains("YouTube limite les requêtes"), "{limited}");
        assert!(!limited.contains("aucune copie trouvée sur"), "{limited}");

        let failed = Miss {
            searched: names(&["YouTube"]),
            failures: vec![("YouTube".into(), "binaire yt-dlp introuvable".into())],
        }
        .message(RICK);
        assert!(
            failed.contains("recherche en échec sur YouTube : binaire yt-dlp introuvable"),
            "{failed}"
        );
    }

    #[test]
    fn a_throttled_open_names_the_rate_limit_832() {
        let e = open_error("src://yt/video/abc", AurisError::other(BOT));
        let msg = e.to_string();
        assert!(msg.contains("copie trouvée (src://yt/video/abc)"), "{msg}");
        assert!(msg.contains("YouTube limite les requêtes"), "{msg}");
        let gone = open_error("src://gone/x", AurisError::SourceNotFound("gone".into()));
        assert!(matches!(gone, AurisError::SourceNotFound(_)));
    }

    #[test]
    fn a_throttled_open_keeps_the_link_private_1039() {
        let throttled = AurisError::Network("GET http://h/a: HTTP 429 Too Many Requests".into());
        let e = open_error("http://bob:PASSMARK@h/a.flac?sig=SECRETMARK", throttled);
        let msg = e.to_string();
        assert!(msg.contains("copie trouvée (http://h/a.flac)"), "{msg}");
        assert!(msg.contains("YouTube limite les requêtes"), "{msg}");
        assert!(!msg.contains("MARK"), "{msg}");
    }

    fn entry(name: &str, secs: Option<f64>) -> BrowseEntry {
        BrowseEntry {
            name: name.into(),
            uri: format!("src://yt/video/{}", name.len()),
            is_dir: false,
            size: None,
            format: None,
            is_audio: true,
            meta: secs.map(|s| EntryMeta {
                duration_secs: Some(s),
                ..EntryMeta::default()
            }),
        }
    }

    fn youtube() -> Source {
        let mut s = Source::new_local("yt", "/tmp");
        s.id = "yt".into();
        s.name = "YouTube".into();
        s
    }

    #[test]
    fn candidates_put_the_choice_and_the_matches_first_832() {
        let w = want(RICK, &["Rick Astley"], 213_000);
        let mut entries = vec![
            entry("Rick Astley - Together Forever", Some(205.0)),
            entry(&format!("Rick Astley - {RICK} (Official)"), Some(214.5)),
            entry(&format!("Rick Astley - {RICK} (Live 1988)"), None),
        ];
        let mut folder = entry("a folder", None);
        folder.is_dir = true;
        entries.push(folder);
        let chosen = entries[2].uri.clone();
        let list = candidates(&w, vec![(youtube(), entries.clone())], None);
        assert_eq!(list.len(), 3, "folders are not offered");
        assert!(list[0].accepted && !list[1].accepted && !list[2].accepted);
        assert_eq!(list[0].title, format!("Rick Astley - {RICK} (Official)"));
        assert_eq!(list[0].duration_gap_secs, Some(1.5));
        assert_eq!(list[0].source_name, "YouTube");
        assert_eq!(list[2].duration_gap_secs, None, "duration unknown");

        let list = candidates(&w, vec![(youtube(), entries)], Some(&chosen));
        assert_eq!(list[0].uri, chosen);
        assert!(list[0].chosen && !list[1].chosen);
    }

    #[test]
    fn candidates_are_five_at_most_832() {
        let w = want(RICK, &["Rick Astley"], 0);
        let entries = (0..12)
            .map(|i| entry(&format!("Rick Astley - {RICK} {}", "x".repeat(i)), None))
            .collect();
        assert_eq!(candidates(&w, vec![(youtube(), entries)], None).len(), 5);
    }

    #[test]
    fn pick_skips_folders_and_other_files() {
        let w = want(RICK, &["Rick Astley"], 0);
        let entry = |name: &str, is_audio, is_dir| BrowseEntry {
            name: name.into(),
            uri: format!("src://q/{name}/{is_dir}"),
            is_dir,
            size: None,
            format: None,
            is_audio,
            meta: None,
        };
        let name = format!("Rick Astley - {RICK}");
        let found = pick(
            &w,
            "q",
            vec![
                entry(&name, false, true),
                entry(&name, false, false),
                entry("Rick Astley - Together Forever", true, false),
                entry(&name, true, false),
            ],
        );
        assert_eq!(found, Some(format!("src://q/{name}/false")));
        assert_eq!(pick(&w, "q", vec![entry(&name, true, true)]), None);
    }

    #[tokio::test]
    async fn find_without_a_searchable_source_says_so_832() {
        let m = SourcesManager::new(vec![Source::new_local("l", "/tmp")]).unwrap();
        let miss = find(&m, &want(RICK, &["Rick Astley"], 0))
            .await
            .unwrap_err();
        assert!(miss.searched.is_empty());
        assert!(miss.message(RICK).contains("aucune source de recherche"));
    }
}
