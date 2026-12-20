//! #316 — YouTube: configurable quality (yt-dlp selector) and live filtering.
//! `format_selector` maps the configured quality to a yt-dlp `-f` selector,
//! and `parse_line` skips live entries (not seekable, playback would fail).
//! #832: audio formats only, no `/best` fallback (it could pick a video).

use auris_sources::youtube::{format_selector, parse_line};

const AUDIO: &str = "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio";

#[test]
fn selecteur_auto_ou_vide_donne_l_audio_seul_832() {
    // m4a first, then webm, then any audio-only stream
    assert_eq!(format_selector("auto"), AUDIO);
    assert_eq!(format_selector(""), AUDIO);
    assert_eq!(format_selector("   "), AUDIO);
}

#[test]
fn selecteur_itag_avec_repli_audio_seul_832() {
    // itag 140 = m4a AAC 128k, 251 = opus 160k: fall back to audio formats if the itag is missing
    assert_eq!(format_selector("140"), format!("140/{AUDIO}"));
    assert_eq!(format_selector("251"), format!("251/{AUDIO}"));
}

#[test]
fn selecteur_brut_passe_tel_quel() {
    assert_eq!(
        format_selector("bestaudio[ext=m4a]/bestaudio"),
        "bestaudio[ext=m4a]/bestaudio"
    );
}

#[test]
fn parse_ligne_ignore_les_lives() {
    // 5th field = live_status (added to PRINT_FMT): is_live / is_upcoming = not playable offline
    assert!(parse_line("yt", "abc123|Titre|Uploader|300|is_live").is_none());
    assert!(parse_line("yt", "abc123|Titre|Uploader|300|is_upcoming").is_none());
    // no 5th field (old format) or empty live_status: keep the entry
    assert!(parse_line("yt", "abc123|Titre|Uploader|300").is_some());
    assert!(parse_line("yt", "abc123|Titre|Uploader|300|").is_some());
    assert!(parse_line("yt", "abc123|Titre|Uploader|300|not_live").is_some());
}

// #316 — music_only: search targets YouTube Music (audio tracks) by default,
// legacy web ytsearch when disabled. Playback stays audio-only either way.
#[test]
fn search_target_music_only_vs_web() {
    assert_eq!(
        auris_sources::youtube::search_target("lofi hip hop", true),
        "https://music.youtube.com/search?q=lofi%20hip%20hop"
    );
    assert_eq!(
        auris_sources::youtube::search_target("lofi hip hop", false),
        "ytsearch25:lofi hip hop"
    );
}

#[test]
fn encode_query_utf8() {
    assert_eq!(
        auris_sources::youtube::encode_query("Daft Punk"),
        "Daft%20Punk"
    );
    assert_eq!(
        auris_sources::youtube::encode_query("beyoncé!"),
        "beyonc%C3%A9%21"
    );
    assert_eq!(
        auris_sources::youtube::encode_query("a-b_c.d~e"),
        "a-b_c.d~e"
    );
}

// #316 — root browse: YouTube Music search (audio tracks, no "Music Video")
// when music_only, legacy web ytsearch otherwise; AURIS_YT_ROOT always wins.
#[test]
fn root_target_music_only_vs_web() {
    unsafe { std::env::remove_var("AURIS_YT_ROOT") };
    let t = auris_sources::youtube::root_target(true);
    assert!(t.starts_with("https://music.youtube.com/search?q="), "{t}");
    assert!(!t.contains("feed/trending"), "{t}");
    let t = auris_sources::youtube::root_target(false);
    assert!(t.starts_with("ytsearch"), "{t}");
    unsafe { std::env::set_var("AURIS_YT_ROOT", "https://www.youtube.com/@LofiGirl") };
    assert_eq!(
        auris_sources::youtube::root_target(true),
        "https://www.youtube.com/@LofiGirl"
    );
    assert_eq!(
        auris_sources::youtube::root_target(false),
        "https://www.youtube.com/@LofiGirl"
    );
    unsafe { std::env::remove_var("AURIS_YT_ROOT") };
}
