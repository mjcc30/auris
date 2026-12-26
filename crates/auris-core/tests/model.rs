//! Tests for the data model (auris-core).

use auris_core::{AudioFormat, Codec, Playlist, Source, SourceKind, Track, is_audio_file};

#[test]
fn audio_extensions_reconnues() {
    assert!(is_audio_file("nas/rock/track01.FLAC"));
    assert!(is_audio_file("dsd/album.dsf"));
    assert!(is_audio_file("a/b/c.DFF"));
    assert!(is_audio_file("x.mp3"));
    assert!(!is_audio_file("notes.txt"));
    assert!(!is_audio_file("cover.jpg"));
    assert!(!is_audio_file("sans_extension"));
}

#[test]
fn dsd_multiplier_valide() {
    assert_eq!(AudioFormat::dsd_multiplier(44100 * 64), Some(1));
    assert_eq!(AudioFormat::dsd_multiplier(44100 * 128), Some(2));
    assert_eq!(AudioFormat::dsd_multiplier(44100 * 256), Some(4));
    assert_eq!(AudioFormat::dsd_multiplier(44100 * 512), Some(8));
    assert_eq!(AudioFormat::dsd_multiplier(48000 * 64), None);
    assert_eq!(AudioFormat::dsd_multiplier(44100), None);
    assert_eq!(AudioFormat::dsd_multiplier(0), None);
}

#[test]
fn format_label() {
    let pcm = AudioFormat::Pcm {
        sample_rate: 44100,
        bits: 16,
        channels: 2,
        codec: None,
    };
    assert_eq!(pcm.label(), "16 bit / 44 kHz / 2 ch");
    let dsd = AudioFormat::Dsd {
        sample_rate: 44100 * 256,
        channels: 2,
    };
    assert_eq!(dsd.label(), "DSD256 / 2 ch");
}

#[test]
fn format_codec_seul_serde_833() {
    // a stream whose codec is known but whose parameters are not (#833):
    // no rate, depth or channel count is invented (#780)
    let f = AudioFormat::CodecOnly { codec: Codec::Mp3 };
    let j = serde_json::to_value(f).unwrap();
    assert_eq!(j, serde_json::json!({"kind": "codec", "codec": "mp3"}));
    let back: AudioFormat = serde_json::from_value(j).unwrap();
    assert_eq!(back, f);
    assert_eq!(f.label(), "mp3");
}

#[test]
fn source_local_json_roundtrip() {
    let s = Source::new_local("NAS", "/mnt/nas/musique");
    let json = serde_json::to_string(&s).unwrap();
    assert!(json.contains("\"kind\":\"local\""), "kind tagge: {json}");
    let back: Source = serde_json::from_str(&json).unwrap();
    assert_eq!(back.name, "NAS");
    assert!(back.enabled);
    match &back.kind {
        SourceKind::Local { path } => assert_eq!(path, "/mnt/nas/musique"),
        other => panic!("kind inattendu: {other:?}"),
    }
}

#[test]
fn source_smb_json_roundtrip() {
    let s = Source::new_smb(
        "NAS-SMB",
        "192.168.1.10",
        "music",
        "user",
        "secret",
        "/flac",
    );
    let json = serde_json::to_string(&s).unwrap();
    assert!(json.contains("\"kind\":\"smb\""));
    let back: Source = serde_json::from_str(&json).unwrap();
    match &back.kind {
        SourceKind::Smb {
            host,
            share,
            user,
            password,
            base_path,
        } => {
            assert_eq!(host, "192.168.1.10");
            assert_eq!(share, "music");
            assert_eq!(user, "user");
            assert_eq!(password, "secret");
            assert_eq!(base_path, "flac");
        }
        other => panic!("kind inattendu: {other:?}"),
    }
}

#[test]
fn source_usb_et_radio_json_roundtrip() {
    let usb = Source::new_usb("Clé USB", "E:\\");
    let json = serde_json::to_string(&usb).unwrap();
    assert!(json.contains("\"kind\":\"usb\""), "{json}");
    let back: Source = serde_json::from_str(&json).unwrap();
    assert!(matches!(&back.kind, SourceKind::Usb { path } if path == "E:\\"));
    assert!(back.kind.is_writable());

    let radio = Source::new_radio("FIP", "https://icecast.radiofrance.fr/fip-hifi.aac");
    let json = serde_json::to_string(&radio).unwrap();
    assert!(json.contains("\"kind\":\"radio\""), "{json}");
    let back: Source = serde_json::from_str(&json).unwrap();
    assert!(matches!(&back.kind, SourceKind::Radio { url } if url.contains("fip")));
    assert!(!back.kind.is_writable());

    // the other kinds
    assert!(SourceKind::Local { path: "/x".into() }.is_writable());
    assert!(
        SourceKind::Smb {
            host: "h".into(),
            share: "s".into(),
            user: "u".into(),
            password: "p".into(),
            base_path: String::new()
        }
        .is_writable()
    );
    assert!(!SourceKind::Http { base_url: None }.is_writable());
    assert!(!SourceKind::Upnp { url: "u".into() }.is_writable());
}

#[test]
fn playlist_json_roundtrip() {
    let p = Playlist {
        id: "pl-1".into(),
        name: "Soirée DSD".into(),
        track_ids: vec!["t1".into(), "t2".into()],
        created_at: 1_800_000_000,
        changed_at: None,
        rules: None,
    };
    let json = serde_json::to_string(&p).unwrap();
    let back: Playlist = serde_json::from_str(&json).unwrap();
    assert_eq!(back.name, "Soirée DSD");
    assert_eq!(back.track_ids.len(), 2);
}

#[test]
fn track_keys_finalise() {
    let mut t = Track::new("src://nas/a/b.flac".into(), "nas".into());
    t.artist = "Édith Piaf".into();
    t.album_artist = "Édith Piaf".into();
    t.album = "La Vie en Rose".into();
    t.finalize_keys();
    assert_eq!(t.artist_key, "édith piaf");
    assert_eq!(t.album_key, "édith piaf|la vie en rose");
    assert_eq!(t.title, "b.flac");
}

#[test]
fn album_key_fusionne_les_variantes_multi_disques() {
    // A multi-disc release tagged "…, Disc 2" on the second disc must share the
    // album key, otherwise the album shows up twice in the library (#559).
    let k1 = Track::album_key_for("Marvin Gaye", "What's Going On (Deluxe Edition)");
    let k2 = Track::album_key_for("Marvin Gaye", "What's Going On [Deluxe Edition], Disc 2");
    assert_eq!(k1, k2);
    assert_eq!(
        Track::album_key_for("A", "Live (CD 1)"),
        Track::album_key_for("A", "Live - CD 2")
    );
    assert_eq!(
        Track::album_key_for("A", "Live (Vol. 1)"),
        Track::album_key_for("A", "Live, Volume 2")
    );
    // Distinct albums must not merge.
    assert_ne!(
        Track::album_key_for("A", "Greatest Hits"),
        Track::album_key_for("A", "Greatest Hits Live")
    );
    // A title made only of a disc marker is not emptied.
    assert_eq!(Track::album_key_for("A", "Disc 2"), "a|disc 2");
}

#[test]
fn album_key_markers_limites_559() {
    // "cd 1/2" is a numeric marker (slash allowed) -> stripped.
    assert_eq!(
        Track::album_key_for("A", "Live CD 1/2"),
        Track::album_key_for("A", "Live")
    );
    // a single letter is a valid marker ("side a") -> stripped.
    assert_eq!(
        Track::album_key_for("A", "Live Side A"),
        Track::album_key_for("A", "Live")
    );
    // but "2x" is not numeric, "ab" is not a single letter, and "hits" is not a
    // marker word: none of these may be stripped.
    assert_ne!(
        Track::album_key_for("A", "Live Disc 2x"),
        Track::album_key_for("A", "Live")
    );
    assert_ne!(
        Track::album_key_for("A", "Live Side AB"),
        Track::album_key_for("A", "Live")
    );
    assert_ne!(
        Track::album_key_for("A", "Greatest Hits 2"),
        Track::album_key_for("A", "Greatest Hits")
    );
}

#[test]
fn finalize_keys_normalise_l_album() {
    let mut t = Track::new("src://nas/a/b.flac".into(), "nas".into());
    t.album_artist = "Marvin Gaye".into();
    t.album = "What's Going On [Deluxe Edition], Disc 2".into();
    t.finalize_keys();
    assert_eq!(
        t.album_key,
        Track::album_key_for("Marvin Gaye", "What's Going On (Deluxe Edition)")
    );
}

#[test]
fn detect_ai_title_marqueurs() {
    use auris_core::detect_ai_title;
    assert!(detect_ai_title("Morceau (AI)"));
    assert!(detect_ai_title("Song [AI]"));
    assert!(detect_ai_title("Tune - AI Generated"));
    assert!(detect_ai_title("généré par IA"));
    assert!(detect_ai_title("AI Cover de …"));
}

#[test]
fn detect_ai_title_pas_de_faux_positif() {
    use auris_core::detect_ai_title;
    assert!(!detect_ai_title("Main Theme"));
    assert!(!detect_ai_title("La Vie en rose"));
    assert!(!detect_ai_title("Ubuntu"));
    assert!(!detect_ai_title(""));
}

#[test]
fn track_ai_flag_serde_optionnel() {
    // the field is absent from the JSON when None (keeps lists light)
    let t = Track::new("src://s/a.flac".into(), "s".into());
    let j = serde_json::to_value(&t).unwrap();
    assert!(j.get("ai_flag").is_none());
    let back: Track = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
    assert_eq!(back.ai_flag, None);
}

#[test]
fn stream_title_keeps_raw_text_and_parsed_track_in_step_672() {
    let mut st = auris_core::PlayerState::default();
    st.set_stream_title(Some("Daft Punk - One More Time".into()));
    let j = serde_json::to_value(&st).unwrap();
    assert_eq!(j["stream_title"], "Daft Punk - One More Time");
    assert_eq!(j["stream_track"]["artist"], "Daft Punk");
    assert_eq!(j["stream_track"]["title"], "One More Time");

    // the station then announces itself: the previous track must not linger
    st.set_stream_title(Some("Radio Paradise".into()));
    let j = serde_json::to_value(&st).unwrap();
    assert_eq!(j["stream_title"], "Radio Paradise");
    assert!(j.get("stream_track").is_none());
}
