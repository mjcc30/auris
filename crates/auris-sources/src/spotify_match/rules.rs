//! Matching rules of a Spotify track (#582): which copy is the same song,
//! which sources are searched first, and the text searched on them.

use std::collections::HashSet;

use auris_core::{SourceKind, Track, search_semantic::tokenize};

use crate::spotify_link::SpotifyTrack;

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

pub(super) fn accepts(want: &SpotifyTrack, copy: &Track) -> bool {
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

/// Position of a source kind in the search `order` (#844); `None` = not
/// searched. Deezer and the other preview-only kinds are never listed: they
/// only play 30 s previews.
pub(super) fn rank(kind: &SourceKind, order: &[&str]) -> Option<usize> {
    let id = match kind {
        SourceKind::Qobuz { .. } => "qobuz",
        SourceKind::Tidal { .. } => "tidal",
        SourceKind::Archive => "archive",
        SourceKind::Youtube { .. } => "youtube",
        _ => return None,
    };
    order.iter().position(|k| *k == id)
}

/// Text to search for a track: its first artist and its bare title.
pub(super) fn search_query(want: &SpotifyTrack) -> String {
    let artist = want.artists.first().map_or("", String::as_str);
    format!("{artist} {}", title_words(&want.title).join(" "))
        .trim()
        .to_string()
}

/// archive.org query: full-text search finds playlists and radio shows that
/// quote the title, so the artist must be the item's creator. The phrase
/// keeps short words and stopwords, which [`tokenize`] drops.
pub(super) fn archive_query(want: &SpotifyTrack) -> String {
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

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(crate) fn want(title: &str, artists: &[&str], duration_ms: u64) -> SpotifyTrack {
        SpotifyTrack {
            title: title.into(),
            artists: artists.iter().map(|a| a.to_string()).collect(),
            album: None,
            duration_ms,
            uri: "spotify:track:x".into(),
            year: None,
            audio_preview_url: None,
            cover_url: None,
        }
    }

    pub(crate) fn copy(artist: &str, title: &str, secs: Option<f64>) -> Track {
        let mut t = Track::new(format!("src://lib/{title}.flac"), "lib".into());
        t.artist = artist.into();
        t.title = title.into();
        t.duration_secs = secs;
        t
    }

    pub(crate) const RICK: &str = "Never Gonna Give You Up";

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
    fn sources_are_searched_in_the_configured_order() {
        let kind = |v| serde_json::from_value::<SourceKind>(v).unwrap();
        let qobuz = kind(serde_json::json!({"kind": "qobuz", "user": "", "password": ""}));
        let tidal = kind(serde_json::json!({"kind": "tidal"}));
        let youtube = kind(serde_json::json!({"kind": "youtube"}));
        let ranks = |order: &[&str]| {
            [&qobuz, &tidal, &SourceKind::Archive, &youtube].map(|k| rank(k, order))
        };
        assert_eq!(
            ranks(&auris_core::STREAM_SOURCES),
            [Some(0), Some(1), Some(2), Some(3)],
            "default: archive.org, lossless and free, before YouTube"
        );
        assert_eq!(
            ranks(&["archive", "youtube", "qobuz", "tidal"]),
            [Some(2), Some(3), Some(0), Some(1)],
            "a configured order wins"
        );
        let local = auris_core::Source::new_local("l", "/tmp").kind;
        let order = auris_core::STREAM_SOURCES;
        assert_eq!(rank(&local, &order), None, "local sources are not searched");
        assert_eq!(rank(&SourceKind::Deezer, &order), None, "30 s previews");
        assert_eq!(
            rank(&SourceKind::SpotifyProbe, &order),
            None,
            "30 s previews"
        );
    }
}
