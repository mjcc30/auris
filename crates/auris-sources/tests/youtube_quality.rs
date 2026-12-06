//! #316 — YouTube : qualité réglable (sélecteur yt-dlp) et filtrage des lives.
//! `format_selector` traduit la qualité configurée en sélecteur `-f` yt-dlp,
//! et `parse_line` ignore les entrées live (non seekables, lecture impossible).

use auris_sources::youtube::{format_selector, parse_line};

#[test]
fn selecteur_auto_ou_vide_donne_bestaudio() {
    assert_eq!(format_selector("auto"), "bestaudio");
    assert_eq!(format_selector(""), "bestaudio");
    assert_eq!(format_selector("   "), "bestaudio");
}

#[test]
fn selecteur_itag_avec_repli_bestaudio() {
    // itag 140 = m4a AAC 128k, 251 = opus 160k : on retombe sur bestaudio si l'itag manque
    assert_eq!(format_selector("140"), "140/bestaudio");
    assert_eq!(format_selector("251"), "251/bestaudio");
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
    // 5e champ = live_status (ajouté à PRINT_FMT) : is_live / is_upcoming = non jouable en différé
    assert!(parse_line("yt", "abc123|Titre|Uploader|300|is_live").is_none());
    assert!(parse_line("yt", "abc123|Titre|Uploader|300|is_upcoming").is_none());
    // pas de 5e champ (vieux format) ou live_status vide : on garde l'entrée
    assert!(parse_line("yt", "abc123|Titre|Uploader|300").is_some());
    assert!(parse_line("yt", "abc123|Titre|Uploader|300|").is_some());
    assert!(parse_line("yt", "abc123|Titre|Uploader|300|not_live").is_some());
}
