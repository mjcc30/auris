//! Matching of Spotify tracks (#582 step 2): finds a playable copy of a track
//! read by [`crate::spotify_link`] in the library or on a streaming source.
//! A copy must hold the title and one of the artists, last about as long, and
//! not be another version (live, remix…) unless the Spotify title says so.

use std::collections::HashSet;

use auris_core::{BrowseEntry, SourceKind, Track, search_semantic::tokenize};

use crate::{SourcesManager, spotify_link::SpotifyTrack};

/// Largest duration gap with a copy, when both durations are known.
const DURATION_TOLERANCE_MS: u64 = 3_000;

/// Versions a copy may be only when the Spotify title names them too.
const VERSION_WORDS: &[&str] = &[
    "live",
    "karaoke",
    "instrumental",
    "cover",
    "remix",
    "edit",
    "acoustic",
    "slowed",
    "sped",
    "nightcore",
    "reverb",
    "8d",
];

/// The title without its decorations: `(feat. X)`, `[Live]`,
/// ` - Remastered 2011`.
fn bare_title(title: &str) -> String {
    let mut bare = String::new();
    let mut depth = 0u32;
    for c in title.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => bare.push(c),
            _ => {}
        }
    }
    bare.split(" - ").next().unwrap_or("").to_string()
}

/// Words of the bare title, cut at ` feat. X`. Falls back to every word when
/// nothing is left.
fn title_words(title: &str) -> Vec<String> {
    let words: Vec<String> = tokenize(&bare_title(title))
        .into_iter()
        .take_while(|w| w != "feat" && w != "ft")
        .collect();
    if words.is_empty() {
        tokenize(title)
    } else {
        words
    }
}

fn accepts(want: &SpotifyTrack, copy: &Track) -> bool {
    let have: HashSet<String> = tokenize(&format!("{} {}", copy.artist, copy.title))
        .into_iter()
        .collect();
    // a version word may sit in the album only (archive.org concert tapes)
    let versions: HashSet<String> = tokenize(&format!("{} {}", copy.album, copy.title))
        .into_iter()
        .chain(have.iter().cloned())
        .collect();
    let named: HashSet<String> = tokenize(&format!(
        "{} {}",
        want.title,
        want.album.as_deref().unwrap_or("")
    ))
    .into_iter()
    .collect();
    let has_all = |words: Vec<String>| words.iter().all(|w| have.contains(w));
    let close = match (want.duration_ms, copy.duration_secs) {
        (0, _) | (_, None) => true,
        (ms, Some(secs)) => ms.abs_diff((secs * 1000.0) as u64) <= DURATION_TOLERANCE_MS,
    };
    has_all(title_words(&want.title))
        && (want.artists.is_empty() || want.artists.iter().any(|a| has_all(tokenize(a))))
        && VERSION_WORDS
            .iter()
            .all(|w| !versions.contains(*w) || named.contains(*w))
        && close
}

/// Order in which the sources are searched; `None` = not searched.
/// Deezer is left out: it only plays 30 s previews.
fn rank(kind: &SourceKind) -> Option<u8> {
    match kind {
        SourceKind::Qobuz { .. } => Some(0),
        SourceKind::Tidal { .. } => Some(1),
        SourceKind::Archive => Some(2),
        SourceKind::Youtube { .. } => Some(3),
        _ => None,
    }
}

/// Text to search for a track: its first artist and its bare title.
pub fn search_query(want: &SpotifyTrack) -> String {
    let artist = want.artists.first().map_or("", String::as_str);
    format!("{artist} {}", title_words(&want.title).join(" "))
        .trim()
        .to_string()
}

/// archive.org query: full-text search finds playlists and radio shows that
/// quote the title, so the artist must be the item's creator. The phrase
/// keeps short words and stopwords, which [`tokenize`] drops.
fn archive_query(want: &SpotifyTrack) -> String {
    let words = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .take_while(|w| !w.eq_ignore_ascii_case("feat") && !w.eq_ignore_ascii_case("ft"))
            .map(str::to_string)
            .collect()
    };
    let mut phrase = words(&bare_title(&want.title));
    if phrase.is_empty() {
        phrase = words(&want.title);
    }
    let title = format!("\"{}\"", phrase.join(" "));
    match want.artists.first() {
        Some(a) => format!("creator:\"{}\" AND {title}", a.replace('"', "")),
        None => title,
    }
}

/// URI of the first copy found: in `local` (library tracks the caller found
/// with [`search_query`]), then on Qobuz, Tidal, archive.org and YouTube in
/// that order.
// shortcut: one search per source and per track, in sequence; a 50-track
// playlist takes minutes on YouTube, so resolve tracks when they are played.
pub async fn find(
    manager: &SourcesManager,
    local: &[Track],
    want: &SpotifyTrack,
) -> Option<String> {
    if let Some(t) = local.iter().find(|t| accepts(want, t)) {
        return Some(t.uri.clone());
    }
    let mut sources: Vec<(u8, auris_core::Source)> = manager
        .list()
        .into_iter()
        .filter(|s| s.enabled)
        .filter_map(|s| rank(&s.kind).map(|r| (r, s)))
        .collect();
    sources.sort_by_key(|(r, _)| *r); // stable: same kind keeps the configured order
    let query = search_query(want);
    for (_, source) in sources {
        let id = source.id;
        let entries = if matches!(source.kind, SourceKind::Youtube { .. }) {
            // web search whatever the source setting: YouTube Music listings
            // carry neither the artist nor the duration
            let (id, query) = (id.clone(), query.clone());
            tokio::task::spawn_blocking(move || crate::youtube::search_sync(&id, &query, false))
                .await
                .ok()
                .and_then(Result::ok)
        } else if matches!(source.kind, SourceKind::Archive) {
            // search results are items: their files are listed
            let (id, query) = (id.clone(), archive_query(want));
            tokio::task::spawn_blocking(move || crate::archive::match_files_sync(&id, &query))
                .await
                .ok()
                .and_then(Result::ok)
        } else if let Some(backend) = manager.backend(&id) {
            backend.search(&query).await.ok()
        } else {
            None
        };
        if let Some(uri) = entries.and_then(|e| pick(want, &id, e)) {
            return Some(uri);
        }
    }
    None
}

/// URI of the first playable copy among the search results of one source.
fn pick(want: &SpotifyTrack, source_id: &str, entries: Vec<BrowseEntry>) -> Option<String> {
    entries
        .into_iter()
        .filter(|e| e.is_audio && !e.is_dir)
        .map(|e| Track::from_entry(e, source_id.to_string()))
        .find(|t| accepts(want, t))
        .map(|t| t.uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(title: &str, artists: &[&str], duration_ms: u64) -> SpotifyTrack {
        SpotifyTrack {
            title: title.into(),
            artists: artists.iter().map(|a| a.to_string()).collect(),
            album: None,
            duration_ms,
            uri: "spotify:track:x".into(),
        }
    }

    fn copy(artist: &str, title: &str, secs: Option<f64>) -> Track {
        let mut t = Track::new(format!("src://lib/{title}.flac"), "lib".into());
        t.artist = artist.into();
        t.title = title.into();
        t.duration_secs = secs;
        t
    }

    const RICK: &str = "Never Gonna Give You Up";

    #[test]
    fn title_words_drop_decorations() {
        let bare = ["never", "gonna", "give", "you", "up"];
        assert_eq!(
            title_words("Never Gonna Give You Up - Remastered 2011"),
            bare
        );
        assert_eq!(title_words("Never Gonna Give You Up (feat. Guest)"), bare);
        assert_eq!(title_words("Never Gonna Give You Up feat. Guest"), bare);
        assert_eq!(title_words("Never Gonna Give You Up [Live]"), bare);
        assert_eq!(
            title_words("(I Can't Get No) Satisfaction"),
            ["satisfaction"]
        );
        assert_eq!(title_words("(Untitled)"), ["untitled"]);
    }

    #[test]
    fn accepts_the_same_song() {
        let w = want(&format!("{RICK} - Remastered"), &["Rick Astley"], 213_000);
        assert!(accepts(&w, &copy("Rick Astley", RICK, Some(214.5))));
        // YouTube: no duration, the artist is in the video title
        let yt = copy(
            "Artiste inconnu",
            &format!("RickAstleyVEVO — Rick Astley - {RICK} (Official Video)"),
            None,
        );
        assert!(accepts(&w, &yt));
        // a second artist is enough; accents and case do not matter
        let w = want("Déjà Vu", &["Guest", "Beyoncé"], 0);
        assert!(accepts(&w, &copy("BEYONCE", "deja vu", Some(240.0))));
    }

    #[test]
    fn rejects_other_songs_and_versions() {
        let w = want(RICK, &["Rick Astley"], 213_000);
        assert!(!accepts(
            &w,
            &copy("Rick Astley", "Together Forever", Some(213.0))
        ));
        assert!(!accepts(&w, &copy("Someone Else", RICK, Some(213.0))));
        assert!(
            !accepts(&w, &copy("Rick Astley", RICK, Some(216.1))),
            "3 s tolerance"
        );
        assert!(accepts(&w, &copy("Rick Astley", RICK, Some(216.0))));
        assert!(accepts(&w, &copy("Rick Astley", RICK, Some(210.0))));
        assert!(!accepts(&w, &copy("Rick Astley", RICK, Some(209.9))));
        assert!(!accepts(
            &w,
            &copy("Rick Astley", &format!("{RICK} (Live)"), None)
        ));
        assert!(!accepts(
            &w,
            &copy("Rick Astley", &format!("{RICK} - Karaoke"), None)
        ));
        assert!(!accepts(
            &w,
            &copy("Fan", &format!("Rick Astley {RICK} edit"), None)
        ));
        // unless the Spotify title asks for that version
        let live = want(&format!("{RICK} - Live"), &["Rick Astley"], 0);
        assert!(accepts(
            &live,
            &copy("Rick Astley", &format!("{RICK} (Live)"), None)
        ));
    }

    #[test]
    fn rejects_a_live_album_unless_spotify_names_it() {
        // archive.org concert tapes say "live" in the item title only
        let mut tape = copy("Joni Mitchell", "All I Want", None);
        tape.album = "Joni Mitchell Live at the Troubadour 1970".into();
        let w = want("All I Want", &["Joni Mitchell"], 0);
        assert!(!accepts(&w, &tape));
        let mut live = w.clone();
        live.album = Some("Live at the Troubadour".into());
        assert!(accepts(&live, &tape));
    }

    /// `cargo test -p auris-sources -- --ignored live_archive`.
    #[tokio::test]
    #[ignore = "network: archive.org"]
    async fn live_archive_finds_a_track() {
        let mut s = auris_core::Source::new_local("ar", "/tmp");
        s.id = "ar".into();
        s.kind = SourceKind::Archive;
        let m = SourcesManager::new(vec![s]).unwrap();
        let w = want("All I Want", &["Joni Mitchell"], 0);
        let uri = find(&m, &[], &w).await;
        assert!(
            uri.is_some_and(|u| u.starts_with("src://ar/file/")),
            "{w:?}"
        );
    }

    #[test]
    fn search_query_is_artist_and_bare_title() {
        let w = want(&format!("{RICK} (feat. X)"), &["Rick Astley", "X"], 0);
        assert_eq!(search_query(&w), "Rick Astley never gonna give you up");
        assert_eq!(search_query(&want(RICK, &[], 0)), "never gonna give you up");
        assert_eq!(
            archive_query(&want(
                &format!("{RICK} (feat. X)"),
                &["Rick \"The\" Astley"],
                0
            )),
            "creator:\"Rick The Astley\" AND \"Never Gonna Give You Up\""
        );
        assert_eq!(archive_query(&want("All I Want", &[], 0)), "\"All I Want\"");
        assert_eq!(
            archive_query(&want("Déjà Vu feat. Y", &[], 0)),
            "\"Déjà Vu\""
        );
        assert_eq!(archive_query(&want("(Untitled)", &[], 0)), "\"Untitled\"");
    }

    #[test]
    fn sources_are_searched_by_quality() {
        let kind = |v| serde_json::from_value::<SourceKind>(v).unwrap();
        let qobuz = kind(serde_json::json!({"kind": "qobuz", "user": "", "password": ""}));
        let tidal = kind(serde_json::json!({"kind": "tidal"}));
        let youtube = kind(serde_json::json!({"kind": "youtube"}));
        assert_eq!(
            [
                rank(&qobuz),
                rank(&tidal),
                rank(&SourceKind::Archive),
                rank(&youtube)
            ],
            [Some(0), Some(1), Some(2), Some(3)],
            "archive.org: lossless and free, before YouTube"
        );
        let local = auris_core::Source::new_local("l", "/tmp").kind;
        assert_eq!(rank(&local), None, "local sources are not searched");
        assert_eq!(rank(&SourceKind::Deezer), None, "30 s previews");
    }

    /// Live check with yt-dlp (`AURIS_YTDLP`):
    /// `cargo test -p auris-sources -- --ignored live_youtube`.
    #[tokio::test]
    #[ignore = "network: open.spotify.com and YouTube, needs yt-dlp"]
    async fn live_youtube_finds_a_spotify_track() {
        let mut s = auris_core::Source::new_local("yt", "/tmp");
        s.id = "yt".into();
        s.kind = serde_json::from_value(serde_json::json!({"kind": "youtube"})).unwrap();
        let m = SourcesManager::new(vec![s]).unwrap();
        let link = crate::spotify_link::parse_link("spotify:track:4cOdK2wGLETKBW3PvgPWqT").unwrap();
        let e = tokio::task::spawn_blocking(move || crate::spotify_link::fetch(&link))
            .await
            .unwrap()
            .unwrap();
        let uri = find(&m, &[], &e.tracks[0]).await;
        assert!(uri.is_some_and(|u| u.starts_with("src://yt/video/")));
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
    async fn library_copy_wins() {
        let m = SourcesManager::new(vec![]).unwrap();
        let w = want(RICK, &["Rick Astley"], 213_000);
        let local = [
            copy("Rick Astley", "Together Forever", Some(213.0)),
            copy("Rick Astley", RICK, Some(213.0)),
        ];
        assert_eq!(
            find(&m, &local, &w).await.as_deref(),
            Some(local[1].uri.as_str())
        );
        assert_eq!(find(&m, &local[..1], &w).await, None);
    }
}
