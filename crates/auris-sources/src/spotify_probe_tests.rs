//! Tests of the Spotify probe source (#872) — kept next to `spotify_probe.rs`
//! (500-line limit per source file, pattern of archive/meta_tests.rs).

use super::*;

const ID: &str = "4cOdK2wGLETKBW3PvgPWqT";

fn track(id: &str, preview: Option<&str>) -> SpotifyTrack {
    SpotifyTrack {
        title: "Never Gonna Give You Up".into(),
        artists: vec!["Rick Astley".into()],
        album: Some("Whenever You Need Somebody".into()),
        duration_ms: 213_560,
        uri: format!("spotify:track:{id}"),
        year: Some(1987),
        audio_preview_url: preview.map(str::to_string),
        cover_url: None,
    }
}

fn entity(kind: LinkKind, cover: Option<&str>, tracks: Vec<SpotifyTrack>) -> SpotifyEntity {
    SpotifyEntity {
        kind,
        name: "Entity".into(),
        tracks,
        cover_url: cover.map(str::to_string),
        artist: None,
        year: None,
    }
}

fn source(fetch: EmbedFetcher, open_url: StreamOpener) -> SpotifyProbeSource {
    SpotifyProbeSource {
        source: Source {
            id: "sp".into(),
            name: "Spotify (30 s)".into(),
            kind: SourceKind::SpotifyProbe,
            enabled: true,
        },
        preview_cache: Arc::new(Mutex::new(HashMap::new())),
        cover_cache: Arc::new(Mutex::new(HashMap::new())),
        fetch,
        open_url,
    }
}

fn failing_opener() -> StreamOpener {
    Arc::new(|_| Err(AurisError::other("open non utilise")))
}

fn ok_opener() -> StreamOpener {
    Arc::new(|_| Ok(Box::new(std::io::Cursor::new(b"mp3".to_vec())) as Box<dyn SeekRead>))
}

#[test]
fn parse_rel_routes_paths() {
    assert_eq!(parse_rel(""), ProbePath::Root);
    assert_eq!(parse_rel("/"), ProbePath::Root);
    let id = || ID.to_string();
    for (path, want) in [
        ("track", ProbePath::Track(id())),
        ("album", ProbePath::Album(id())),
        ("playlist", ProbePath::Playlist(id())),
        ("artist", ProbePath::Artist(id())),
        ("unknown", ProbePath::Unknown),
    ] {
        assert_eq!(parse_rel(&format!("{path}/{ID}")), want, "{path}");
    }
    // "track/" trims to "track" — no id, so unknown
    assert_eq!(parse_rel("track/"), ProbePath::Unknown);
}

/// The id is put into the address of the embed page as it is (#881).
#[test]
fn only_a_spotify_id_reaches_the_embed_address_881() {
    let fetch: EmbedFetcher = Arc::new(|l| panic!("fetched {}", l.id));
    let s = source(fetch, failing_opener());
    for rel in [
        "track/abc".to_string(),
        "track/../../search".to_string(),
        format!("album/{ID}?si=1"),
        format!("playlist/{ID}/extra"),
        "artist/4cOdK2wGLETKBW3PvgPW-T".to_string(),
    ] {
        assert_eq!(parse_rel(&rel), ProbePath::Unknown, "{rel}");
        assert_eq!(s.cover_url(&rel), None, "{rel}");
        let listed = list_sync("sp", &rel, &s.preview_cache, &s.cover_cache, &s.fetch);
        assert!(listed.is_err(), "{rel}");
    }
}

/// Playing a path goes to the same address as listing it.
#[tokio::test]
async fn open_refuses_what_is_not_a_track_id_881() {
    let fetch: EmbedFetcher = Arc::new(|l| panic!("fetched {}", l.id));
    let s = source(fetch, failing_opener());
    for rel in ["track/../../search", "track/abc", &format!("album/{ID}")] {
        assert!(
            matches!(s.open(rel).await, Err(AurisError::InvalidUri(_))),
            "{rel}"
        );
    }
}

#[test]
fn browse_uri_pointe_vers_l_arbre_de_la_sonde_872() {
    for (kind, path) in [
        (LinkKind::Track, "track"),
        (LinkKind::Album, "album"),
        (LinkKind::Playlist, "playlist"),
        (LinkKind::Artist, "artist"),
    ] {
        let link = SpotifyLink {
            kind,
            id: ID.to_string(),
        };
        assert_eq!(browse_uri("spp", &link), format!("src://spp/{path}/{ID}"));
    }
}

#[test]
fn track_entry_builds_playable_entry_872() {
    let t = track(ID, Some("https://p.scdn.co/mp3-preview/abc"));
    let e = track_entry("sp", &t).unwrap();
    assert!(e.is_audio);
    assert!(!e.is_dir);
    assert_eq!(e.name, "Rick Astley — Never Gonna Give You Up");
    assert_eq!(e.uri, format!("src://sp/track/{ID}"));
    // the full title plays, found on another source (#666): its format is
    // not known before the title is opened (#1209)
    assert_eq!(e.format, None);
    let m = e.meta.expect("meta filled (#833)");
    assert_eq!(m.title, "Never Gonna Give You Up");
    assert_eq!(m.artist, "Rick Astley");
    assert_eq!(m.album, "Whenever You Need Somebody");
    assert_eq!(m.duration_secs, Some(213.56));
    assert_eq!(m.year, Some(1987));
    assert_eq!(
        m.external_url.as_deref(),
        Some(format!("https://open.spotify.com/track/{ID}").as_str())
    );
}

#[test]
fn track_entry_sans_uri_rejetee() {
    let t = SpotifyTrack {
        title: "x".into(),
        artists: vec![],
        album: None,
        duration_ms: 0,
        uri: String::new(),
        year: None,
        audio_preview_url: None,
        cover_url: None,
    };
    assert!(track_entry("sp", &t).is_none());
}

#[test]
fn track_entry_multi_artistes_joints() {
    let t = SpotifyTrack {
        title: "VOGUE".into(),
        artists: vec!["Don Toliver".into(), "Tame Impala".into()],
        album: None,
        duration_ms: 187_906,
        uri: format!("spotify:track:{ID}"),
        year: None,
        audio_preview_url: None,
        cover_url: None,
    };
    let e = track_entry("sp", &t).unwrap();
    assert_eq!(e.name, "Don Toliver, Tame Impala — VOGUE");
    let m = e.meta.unwrap();
    assert_eq!(m.artist, "Don Toliver, Tame Impala");
    assert_eq!(m.album, "");
}

#[test]
fn source_kind_serde() {
    let src: Source = serde_json::from_str(
        r#"{"id":"sp","name":"Spotify (30 s)","enabled":true,"kind":"spotifyprobe"}"#,
    )
    .unwrap();
    assert!(matches!(src.kind, SourceKind::SpotifyProbe));
    let s = serde_json::to_string(&src).unwrap();
    assert!(s.contains(r#""kind":"spotifyprobe""#), "{s}");
}

#[test]
fn racine_ou_chemin_inconnu() {
    let previews = Mutex::new(HashMap::new());
    let covers = Mutex::new(HashMap::new());
    let fetch: EmbedFetcher = Arc::new(|_| panic!("the root must not fetch"));
    // Root returns the help entry without network
    let entries = list_sync("sp", "", &previews, &covers, &fetch).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(!entries[0].is_audio);
    assert!(!entries[0].is_dir);
    assert!(entries[0].name.contains("Recherche"), "{}", entries[0].name);
    // Unknown path is an error
    assert!(list_sync("sp", "nimportequoi", &previews, &covers, &fetch).is_err());
}

#[test]
fn list_piste_remplit_les_caches_et_liste_l_extrait_872() {
    let previews = Mutex::new(HashMap::new());
    let covers = Mutex::new(HashMap::new());
    let fetch: EmbedFetcher = Arc::new(|_| {
        Ok(entity(
            LinkKind::Track,
            Some("https://i.scdn.co/image/t"),
            vec![track(ID, Some("https://p.scdn.co/mp3-preview/x"))],
        ))
    });
    let entries = list_sync("sp", &format!("track/{ID}"), &previews, &covers, &fetch).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].is_audio);
    assert_eq!(entries[0].uri, format!("src://sp/track/{ID}"));
    assert_eq!(
        previews.lock().unwrap().get(ID).map(String::as_str),
        Some("https://p.scdn.co/mp3-preview/x")
    );
    assert_eq!(
        covers
            .lock()
            .unwrap()
            .get(&format!("track/{ID}"))
            .map(String::as_str),
        Some("https://i.scdn.co/image/t")
    );
}

#[test]
fn fetch_entity_remplit_previews_et_pochettes_872() {
    let previews = Mutex::new(HashMap::new());
    let covers = Mutex::new(HashMap::new());
    let fetch: EmbedFetcher = Arc::new(|_| {
        Ok(entity(
            LinkKind::Album,
            Some("https://i.scdn.co/image/ab"),
            vec![track(ID, Some("https://p.scdn.co/mp3-preview/x"))],
        ))
    });
    let link = SpotifyLink {
        kind: LinkKind::Album,
        id: ID.to_string(),
    };
    fetch_entity(&link, &format!("album/{ID}"), &previews, &covers, &fetch).unwrap();
    assert_eq!(
        previews.lock().unwrap().get(ID).map(String::as_str),
        Some("https://p.scdn.co/mp3-preview/x")
    );
    let covers = covers.lock().unwrap();
    assert_eq!(
        covers.get(&format!("album/{ID}")).map(String::as_str),
        Some("https://i.scdn.co/image/ab")
    );
    assert_eq!(
        covers.get(&format!("track/{ID}")).map(String::as_str),
        Some("https://i.scdn.co/image/ab"),
        "an album cover describes its tracks"
    );
}

#[test]
fn fetch_entity_playlist_ne_prete_pas_sa_pochette_aux_pistes_872() {
    let previews = Mutex::new(HashMap::new());
    let covers = Mutex::new(HashMap::new());
    let fetch: EmbedFetcher = Arc::new(|_| {
        Ok(entity(
            LinkKind::Playlist,
            Some("https://i.scdn.co/image/pl"),
            vec![track(ID, None)],
        ))
    });
    let link = SpotifyLink {
        kind: LinkKind::Playlist,
        id: ID.to_string(),
    };
    fetch_entity(&link, &format!("playlist/{ID}"), &previews, &covers, &fetch).unwrap();
    let covers = covers.lock().unwrap();
    assert_eq!(
        covers.get(&format!("playlist/{ID}")).map(String::as_str),
        Some("https://i.scdn.co/image/pl")
    );
    assert_eq!(
        covers.get(&format!("track/{ID}")),
        None,
        "a playlist cover does not describe its tracks"
    );
}

#[test]
fn cover_url_sert_le_cache_puis_fetch_une_page_embed_872() {
    let fetches = Arc::new(Mutex::new(0usize));
    let f = fetches.clone();
    let fetch: EmbedFetcher = Arc::new(move |_| {
        *f.lock().unwrap() += 1;
        Ok(entity(
            LinkKind::Album,
            Some("https://i.scdn.co/image/ab"),
            vec![track(ID, None)],
        ))
    });
    let s = source(fetch, failing_opener());
    // cache miss: one embed fetch, cached for the path and its tracks
    assert_eq!(
        s.cover_url(&format!("album/{ID}")).as_deref(),
        Some("https://i.scdn.co/image/ab")
    );
    assert_eq!(*fetches.lock().unwrap(), 1);
    assert_eq!(
        s.cover_url(&format!("track/{ID}")).as_deref(),
        Some("https://i.scdn.co/image/ab")
    );
    assert_eq!(
        *fetches.lock().unwrap(),
        1,
        "the album cover is cached for its tracks"
    );
    // root and unknown paths: no cover, no fetch
    assert_eq!(s.cover_url(""), None);
    assert_eq!(s.cover_url("nimportequoi"), None);
    assert_eq!(*fetches.lock().unwrap(), 1);
}

#[test]
fn cover_url_none_si_le_fetch_echoue_872() {
    let fetch: EmbedFetcher = Arc::new(|_| Err(AurisError::other("réseau")));
    let s = source(fetch, failing_opener());
    assert_eq!(s.cover_url(&format!("track/{ID}")), None);
}

#[test]
fn open_evince_l_url_perimee_et_reessaie_une_fois_872() {
    let previews = Mutex::new(HashMap::new());
    previews
        .lock()
        .unwrap()
        .insert(ID.to_string(), "https://p.scdn.co/stale".to_string());
    let fetches = Arc::new(Mutex::new(0usize));
    let f = fetches.clone();
    let fetch: EmbedFetcher = Arc::new(move |_| {
        let mut n = f.lock().unwrap();
        *n += 1;
        let url = if *n == 1 {
            "https://p.scdn.co/fresh"
        } else {
            "https://p.scdn.co/fresh2"
        };
        Ok(entity(LinkKind::Track, None, vec![track(ID, Some(url))]))
    });
    let opened = Arc::new(Mutex::new(Vec::new()));
    let o = opened.clone();
    let open_url: StreamOpener = Arc::new(move |url| {
        o.lock().unwrap().push(url.to_string());
        if url.ends_with("stale") {
            Err(AurisError::other("410 Gone"))
        } else {
            Ok(Box::new(std::io::Cursor::new(b"mp3".to_vec())) as Box<dyn SeekRead>)
        }
    });
    open_sync(ID, &previews, &fetch, &open_url).unwrap();
    // the stale cached URL is tried first, then evicted and refetched once
    assert_eq!(*fetches.lock().unwrap(), 1);
    assert_eq!(
        *opened.lock().unwrap(),
        vec![
            "https://p.scdn.co/stale".to_string(),
            "https://p.scdn.co/fresh".to_string()
        ]
    );
    assert_eq!(
        previews.lock().unwrap().get(ID).map(String::as_str),
        Some("https://p.scdn.co/fresh")
    );
    // a second open hits the fresh cache: no fetch, no retry
    open_sync(ID, &previews, &fetch, &open_url).unwrap();
    assert_eq!(*fetches.lock().unwrap(), 1);
    assert_eq!(opened.lock().unwrap().len(), 3);
}

#[test]
fn open_sans_echec_ne_refetch_pas_872() {
    let previews = Mutex::new(HashMap::new());
    previews
        .lock()
        .unwrap()
        .insert(ID.to_string(), "https://p.scdn.co/ok".to_string());
    let fetches = Arc::new(Mutex::new(0usize));
    let f = fetches.clone();
    let fetch: EmbedFetcher = Arc::new(move |_| {
        *f.lock().unwrap() += 1;
        Ok(entity(LinkKind::Track, None, vec![]))
    });
    open_sync(ID, &previews, &fetch, &ok_opener()).unwrap();
    assert_eq!(*fetches.lock().unwrap(), 0, "cache hit: no embed fetch");
    assert_eq!(
        previews.lock().unwrap().get(ID).map(String::as_str),
        Some("https://p.scdn.co/ok")
    );
}

#[test]
fn open_echoue_si_le_refetch_est_aussi_illisible_872() {
    let previews = Mutex::new(HashMap::new());
    let fetch: EmbedFetcher = Arc::new(|_| {
        Ok(entity(
            LinkKind::Track,
            None,
            vec![track(ID, Some("https://p.scdn.co/x"))],
        ))
    });
    let open_url: StreamOpener = Arc::new(|_| Err(AurisError::other("illisible")));
    let err = match open_sync(ID, &previews, &fetch, &open_url) {
        Ok(_) => panic!("open must fail"),
        Err(e) => e,
    };
    assert!(err.to_string().contains("illisible"), "{err}");
    // the refetched URL stays cached for the next attempt
    assert_eq!(
        previews.lock().unwrap().get(ID).map(String::as_str),
        Some("https://p.scdn.co/x")
    );
}

#[test]
fn spotify_id_from_uri_extrait_id() {
    assert_eq!(
        spotify_id_from_uri(&format!("spotify:track:{ID}")),
        Some(ID.to_string())
    );
    assert_eq!(
        spotify_id_from_uri(&format!("https://open.spotify.com/track/{ID}")),
        Some(ID.to_string())
    );
    assert_eq!(spotify_id_from_uri("not-a-spotify-uri"), None);
    assert_eq!(spotify_id_from_uri(""), None);
}
