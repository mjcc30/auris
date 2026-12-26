//! What MPD apps read of the library: searches, lists and folders (#1096).

mod mpd_common;

use mpd_common::{server, values};

const S1: &str = "Music/Alpha/First Light/01 Song 1.flac";
const S2: &str = "Music/Alpha/First Light/02 Song 2.flac";
const S3: &str = "Music/Alpha/Second Wind/01 Song 3.flac";
const QUOTE: &str = "Music/Zed/Say Yes/01 Quote.flac";
const LOOSE: &str = "Music/Zed/loose.flac";

#[tokio::test]
async fn a_song_has_its_tags_and_no_place_outside_the_queue_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;

    let out = c.ok("find title \"Song 1\"").await;
    for line in [
        format!("file: {S1}"),
        "Added: 2023-11-14T22:13:20Z".into(),
        "Format: 44100:16:2".into(),
        "Artist: Alpha".into(),
        "AlbumArtist: Alpha".into(),
        "Album: First Light".into(),
        "Title: Song 1".into(),
        "Track: 1".into(),
        "Disc: 1".into(),
        "Date: 1999".into(),
        "Genre: Rock".into(),
        "Time: 20".into(),
        "duration: 20.000".into(),
    ] {
        assert!(out.contains(&line), "{line} missing in {out:?}");
    }
    assert!(values(&out, "Pos").is_empty() && values(&out, "Id").is_empty());
    // one line for each genre
    let genres = c.values("find title \"Song 3\"", "Genre").await;
    assert_eq!(genres, ["Rock", "Pop"]);
}

#[tokio::test]
async fn a_scanned_file_has_the_date_of_the_file_1096() {
    let server = server();
    // one second of silence, WAV
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&(36 + 4000u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&[1, 0, 1, 0]);
    wav.extend_from_slice(&2000u32.to_le_bytes());
    wav.extend_from_slice(&4000u32.to_le_bytes());
    wav.extend_from_slice(&[2, 0, 16, 0]);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&4000u32.to_le_bytes());
    wav.resize(wav.len() + 4000, 0);
    let path = server.music.join("a.wav");
    std::fs::write(&path, wav).unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    file.set_modified(at).unwrap();
    drop(file);
    server.state.library.scan_source(&server.source_id).unwrap();
    for _ in 0..200 {
        if !server.state.library.scan_status().running {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let mut c = server.client().await;
    let out = c.ok("lsinfo Music").await;
    assert_eq!(
        values(&out, "Last-Modified"),
        ["2020-09-13T12:26:40Z"],
        "{out:?}"
    );
}

#[tokio::test]
async fn find_is_exact_and_search_ignores_case_and_accents_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;
    let files = |out: Vec<String>| values(&out, "file");

    assert_eq!(files(c.ok("find album \"First Light\"").await), [S1, S2]);
    assert!(c.ok("find album \"first light\"").await.is_empty());
    assert!(c.ok("find album First").await.is_empty());
    assert_eq!(files(c.ok("search album \"st li\"").await), [S1, S2]);
    assert_eq!(files(c.ok("search artist ALP").await), [S1, S2, S3]);
    assert_eq!(files(c.ok("search any wind").await), [S3]);
    assert_eq!(files(c.ok("search file loose").await), [LOOSE]);
    assert_eq!(
        files(c.ok("find file \"Music/Zed/loose.flac\"").await),
        [LOOSE]
    );
    assert_eq!(
        files(
            c.ok("find album \"First Light\" albumartist Alpha title \"Song 2\"")
                .await
        ),
        [S2]
    );
}

#[tokio::test]
async fn filter_expressions_are_understood_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;
    for (filter, expected) in [
        (r#"(Album == \"First Light\")"#, &[S1, S2][..]),
        (
            r#"((Album == \"First Light\") AND (Title != \"Song 1\"))"#,
            &[S2],
        ),
        (r#"(!(artist == \"Alpha\"))"#, &[LOOSE, QUOTE]),
        (r#"(title contains \"ong\")"#, &[S1, S2, S3, LOOSE]),
        (r#"(title starts_with \"Loose\")"#, &[LOOSE]),
        (r#"(title !contains \"Song\")"#, &[QUOTE]),
        (r#"(base \"Music/Zed\")"#, &[LOOSE, QUOTE]),
        (r#"((base \"Music/Alpha\") AND (date == \"2000\"))"#, &[S3]),
        (r#"(any contains \"Pop\")"#, &[S3]),
        (r#"(genre == 'Pop')"#, &[S3]),
        (r#"(title eq_ci \"song 1\")"#, &[S1]),
    ] {
        let found = c.values(&format!("find \"{filter}\""), "file").await;
        assert_eq!(found, expected, "{filter}");
    }
    // search: the same words without regard to case
    let found = c
        .values(r#"search "(title contains \"LOOSE\")""#, "file")
        .await;
    assert_eq!(found, [LOOSE]);
    for bad in [r#"(Album = \"x\")"#, r#"(Album == \"x\""#, "()"] {
        let ack = c.ack(&format!("find \"{bad}\"")).await;
        assert!(ack.starts_with("ACK [2@0] {find}"), "{bad}: {ack}");
    }
    // parentheses without end: refused, not a crash
    let deep = "(!".repeat(20_000);
    let ack = c.ack(&format!("find \"{deep}\"")).await;
    assert!(ack.starts_with("ACK [2@0] {find}"), "{ack}");
}

#[tokio::test]
async fn results_are_sorted_and_cut_to_a_window_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;

    let found = c.values("find albumartist Alpha sort -Date", "file").await;
    assert_eq!(found[0], S3);
    let found = c
        .values("find albumartist Alpha sort Track window 1:3", "Title")
        .await;
    assert_eq!(found.len(), 2);
    assert_eq!(found[1], "Song 2");
    let found = c.values("search title song window 0:2", "file").await;
    assert_eq!(found, [S1, S2]);
}

#[tokio::test]
async fn list_filters_and_groups_as_mpd_does_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;

    assert_eq!(
        c.ok("list albumartist").await,
        ["AlbumArtist: Alpha", "AlbumArtist: Zed"]
    );
    assert_eq!(
        c.ok("list album albumartist Alpha").await,
        ["Album: First Light", "Album: Second Wind"]
    );
    // the old form: the artist alone
    assert_eq!(
        c.ok("list album Alpha").await,
        ["Album: First Light", "Album: Second Wind"]
    );
    assert_eq!(
        c.ok(r#"list album "(AlbumArtist == \"Zed\")""#).await,
        ["Album: Loose", r#"Album: Say "Yes" \ No"#]
    );
    assert_eq!(
        c.ok("list genre").await,
        ["Genre: ", "Genre: Pop", "Genre: Rock"]
    );
    // the last group is the outermost
    assert_eq!(
        c.ok("list album group albumartist group date").await,
        [
            "Date: ",
            "AlbumArtist: Zed",
            "Album: Loose",
            r#"Album: Say "Yes" \ No"#,
            "Date: 1999",
            "AlbumArtist: Alpha",
            "Album: First Light",
            "Date: 2000",
            "AlbumArtist: Alpha",
            "Album: Second Wind",
        ]
    );
    let ack = c.ack("list foo").await;
    assert!(ack.starts_with("ACK [2@0] {list}"), "{ack}");
}

/// Each repeat would multiply the rows of a song with two genres.
#[tokio::test]
async fn a_repeated_group_is_refused_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;

    for command in [
        "list genre group genre",
        "list title group genre group Genre",
        "list title group album group date group album",
        "list album group musicbrainz_albumid group musicbrainz_albumid",
    ] {
        assert_eq!(
            c.ack(command).await,
            "ACK [2@0] {list} Conflicting group",
            "{command}"
        );
    }
    assert!(!c.ok("list title group genre group album").await.is_empty());
}

/// What M.A.L.P. asks as soon as it sees a MusicBrainz tag.
#[tokio::test]
async fn a_tag_of_mpd_that_no_song_has_is_empty_and_not_refused_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;

    assert_eq!(
        c.ok("list album albumartist Alpha group albumartist group musicbrainz_albumid group date")
            .await,
        [
            "Date: 1999",
            "MUSICBRAINZ_ALBUMID: ",
            "AlbumArtist: Alpha",
            "Album: First Light",
            "Date: 2000",
            "MUSICBRAINZ_ALBUMID: ",
            "AlbumArtist: Alpha",
            "Album: Second Wind",
        ]
    );
    assert_eq!(
        c.ok("list artist group MUSICBRAINZ_ARTISTID").await,
        ["MUSICBRAINZ_ARTISTID: ", "Artist: Alpha", "Artist: Zed"]
    );
    assert_eq!(c.ok("list performer").await, ["Performer: "]);
    assert!(c.ok("find performer x").await.is_empty());
    assert_eq!(c.values("find performer \"\"", "file").await.len(), 5);
    assert_eq!(
        c.ok("count group performer").await,
        ["Performer: ", "songs: 5", "playtime: 100"]
    );
    c.ok("find artist Alpha sort Performer").await;
    // without a name to sort by, the name itself
    assert_eq!(
        c.ok("list albumartistsort").await,
        ["AlbumArtistSort: Alpha", "AlbumArtistSort: Zed"]
    );
    assert_eq!(
        c.values("find artistsort Zed", "file").await,
        [LOOSE, QUOTE]
    );
    // asking for it brings no other tag
    c.ok("tagtypes clear").await;
    c.ok("tagtypes enable Performer ArtistSort").await;
    assert!(c.ok("tagtypes").await.is_empty());
}

#[tokio::test]
async fn count_adds_up_songs_and_time_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;

    assert_eq!(
        c.ok("count albumartist Alpha").await,
        ["songs: 3", "playtime: 60"]
    );
    assert_eq!(
        c.ok("count albumartist alpha").await,
        ["songs: 0", "playtime: 0"]
    );
    assert_eq!(
        c.ok("searchcount artist alpha").await,
        ["songs: 3", "playtime: 60"]
    );
    assert_eq!(
        c.ok("count group albumartist").await,
        [
            "AlbumArtist: Alpha",
            "songs: 3",
            "playtime: 60",
            "AlbumArtist: Zed",
            "songs: 2",
            "playtime: 40",
        ]
    );
}

#[tokio::test]
async fn matches_are_added_to_the_queue_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;

    c.ok("findadd album \"Second Wind\"").await;
    c.ok("searchadd artist zed").await;
    let queued = c.values("playlistinfo", "file").await;
    assert_eq!(queued, [S3, LOOSE, QUOTE]);
}

#[tokio::test]
async fn every_name_of_a_folder_list_can_be_sent_back_1096() {
    let server = server();
    server.fill();
    server
        .state
        .library
        .create_playlist("Mine", Vec::new())
        .unwrap();
    let mut c = server.client().await;

    let root = c.ok("lsinfo").await;
    assert_eq!(values(&root, "directory"), ["Music"]);
    assert_eq!(values(&root, "playlist"), ["Mine"]);
    for root_name in ["\"\"", "\"/\""] {
        let same = c.ok(&format!("lsinfo {root_name}")).await;
        assert_eq!(values(&same, "directory"), ["Music"], "{root_name}");
    }

    let music = c.ok("lsinfo Music").await;
    assert_eq!(values(&music, "directory"), ["Music/Alpha", "Music/Zed"]);
    // files before folders
    let zed = c.ok("lsinfo \"Music/Zed\"").await;
    let names: Vec<&String> = zed
        .iter()
        .filter(|l| l.starts_with("file: ") || l.starts_with("directory: "))
        .collect();
    assert_eq!(
        names,
        [
            &format!("file: {LOOSE}"),
            &"directory: Music/Zed/Say Yes".to_string()
        ]
    );
    assert!(zed.contains(&"Title: Loose Song".to_string()), "{zed:?}");

    let all = c.ok("listall").await;
    assert_eq!(
        all,
        [
            "directory: Music".to_string(),
            "directory: Music/Alpha".into(),
            "directory: Music/Alpha/First Light".into(),
            format!("file: {S1}"),
            format!("file: {S2}"),
            "directory: Music/Alpha/Second Wind".into(),
            format!("file: {S3}"),
            "directory: Music/Zed".into(),
            format!("file: {LOOSE}"),
            "directory: Music/Zed/Say Yes".into(),
            format!("file: {QUOTE}"),
        ]
    );
    let alpha = c.ok("listallinfo \"Music/Alpha\"").await;
    assert_eq!(alpha[0], "directory: Music/Alpha");
    assert_eq!(values(&alpha, "file"), [S1, S2, S3]);
    assert_eq!(values(&alpha, "Album").len(), 3);
    assert_eq!(
        c.values("listall \"Music/Zed/loose.flac\"", "file").await,
        [LOOSE]
    );

    let listed = c.ok("listfiles \"Music/Zed\"").await;
    assert_eq!(values(&listed, "file"), ["loose.flac"]);
    assert_eq!(values(&listed, "directory"), ["Say Yes"]);

    let ack = c.ack("listallinfo \"Music/Nope\"").await;
    assert_eq!(ack, "ACK [50@0] {listallinfo} No such directory");
}

#[tokio::test]
async fn an_update_never_scans_a_source_without_files_1096() {
    let server = server();
    let radio = auris_core::Source::new_radio("FIP", "http://radio.invalid/live");
    server.state.sources.add(radio).unwrap();
    let mut c = server.client().await;
    for command in ["update", "rescan"] {
        let ack = c.ack(&format!("{command} FIP")).await;
        assert_eq!(ack, format!("ACK [50@0] {{{command}}} Nothing to scan"));
    }
    assert_eq!(server.state.library.changes().borrow().scans, 0);
}

#[tokio::test]
async fn the_small_questions_of_apps_are_answered_1096() {
    let server = server();
    let mut c = server.client().await;

    for command in [
        "protocol",
        "protocol available",
        "protocol clear",
        "protocol all",
        "binarylimit 8192",
        "clearerror",
        "channels",
        "partition default",
        "crossfade 3",
        "replay_gain_mode track",
        "tagtypes available",
    ] {
        c.ok(command).await;
    }
    assert_eq!(c.values("status", "xfade").await, ["3"]);
    assert_eq!(c.values("status", "partition").await, ["default"]);
    assert_eq!(
        c.values("replay_gain_status", "replay_gain_mode").await,
        ["track"]
    );
    assert_eq!(c.values("listpartitions", "partition").await, ["default"]);
    assert_eq!(c.values("getvol", "volume").await, ["50"]);
    assert!(!c.values("decoders", "suffix").await.is_empty());
    assert!(
        c.values("urlhandlers", "handler")
            .await
            .contains(&"http://".into())
    );
    assert_eq!(c.ok("listmounts").await, ["mount: "]);
    assert!(c.ack("partition other").await.starts_with("ACK [50@0]"));
    assert_eq!(c.values("update", "updating_db").await, ["1"]);

    let commands = c.values("commands", "command").await;
    for name in [
        "command_list_begin",
        "idle",
        "playlistid",
        "playlistfind",
        "shuffle",
        "swap",
        "findadd",
        "searchadd",
        "count",
        "listall",
        "listallinfo",
        "listfiles",
        "update",
        "rescan",
        "protocol",
        "binarylimit",
        "getvol",
        "decoders",
    ] {
        if name != "command_list_begin" {
            assert!(commands.contains(&name.to_string()), "{name}");
        }
    }
    // every listed command is known
    for name in &commands {
        if name == "close" || name == "idle" {
            continue;
        }
        let out = c.run(name).await;
        assert!(!out.last().unwrap().contains("unknown command"), "{name}");
    }
}

#[tokio::test]
async fn each_client_chooses_the_tags_it_wants_1096() {
    let server = server();
    server.fill();
    let (mut c, mut other) = (server.client().await, server.client().await);

    c.ok("tagtypes clear").await;
    assert!(c.ok("tagtypes").await.is_empty());
    let out = c.ok("find title \"Song 1\"").await;
    assert!(values(&out, "Album").is_empty(), "{out:?}");
    assert_eq!(values(&out, "file"), [S1]);
    c.ok("tagtypes enable Album Title").await;
    let out = c.ok("find title \"Song 1\"").await;
    assert_eq!(values(&out, "Album"), ["First Light"]);
    assert!(values(&out, "Artist").is_empty(), "{out:?}");
    c.ok("tagtypes disable Title").await;
    assert_eq!(c.values("tagtypes", "tagtype").await, ["Album"]);
    c.ok("tagtypes all").await;
    assert!(c.values("tagtypes", "tagtype").await.len() > 5);

    assert!(other.values("tagtypes", "tagtype").await.len() > 5);
    assert!(c.ack("tagtypes enable Nope").await.starts_with("ACK [2@0]"));
}
