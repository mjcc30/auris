//! Stored playlists edited by MPD apps (#1096). The refusals are those of a
//! real MPD 0.24.4 to the same commands.

mod mpd_common;

use auris_core::SmartRules;
use mpd_common::{Client, Server, restore_playlists, server, values};

const S1: &str = "Music/Alpha/First Light/01 Song 1.flac";
const S2: &str = "Music/Alpha/First Light/02 Song 2.flac";
const S3: &str = "Music/Alpha/Second Wind/01 Song 3.flac";
const LOOSE: &str = "Music/Zed/loose.flac";

async fn songs(c: &mut Client, name: &str) -> Vec<String> {
    c.values(&format!("listplaylist \"{name}\""), "file").await
}

async fn names(c: &mut Client) -> Vec<String> {
    c.values("listplaylists", "playlist").await
}

fn filled() -> Server {
    let server = server();
    server.fill();
    server
}

/// The playlist "Mix" with these songs.
async fn mix(c: &mut Client, songs: &[&str]) {
    for song in songs {
        c.ok(&format!("playlistadd Mix \"{song}\"")).await;
    }
}

#[tokio::test]
async fn the_queue_is_saved_in_the_three_modes_1096() {
    let server = filled();
    let mut c = server.client().await;
    c.ok(&format!("add \"{S1}\"")).await;

    for mode in ["append", "replace"] {
        let ack = c.ack(&format!("save Mix {mode}")).await;
        assert_eq!(ack, "ACK [50@0] {save} No such playlist");
    }
    c.ok("save Mix").await;
    assert_eq!(songs(&mut c, "Mix").await, [S1]);
    for again in ["save Mix", "save Mix create"] {
        let ack = c.ack(again).await;
        assert_eq!(ack, "ACK [56@0] {save} Playlist already exists");
    }
    c.ok(&format!("add \"{S2}\"")).await;
    c.ok("save Mix append").await;
    assert_eq!(songs(&mut c, "Mix").await, [S1, S1, S2]);
    c.ok("save Mix replace").await;
    assert_eq!(songs(&mut c, "Mix").await, [S1, S2]);
    let ack = c.ack("save Mix other").await;
    assert!(ack.starts_with("ACK [2@0] {save} Unrecognized save mode"));

    // the same playlist as everywhere else in Auris
    let all = server.state.library.playlists();
    assert_eq!((all.len(), &*all[0].name), (1, "Mix"));
    assert_eq!(all[0].track_ids.len(), 2);
    let length = c.ok("playlistlength Mix").await;
    assert_eq!(length, ["songs: 2", "playtime: 40"]);
}

#[tokio::test]
async fn a_saved_radio_is_kept_and_a_song_is_not_doubled_1096() {
    let server = filled();
    let library = &server.state.library;
    let mut c = server.client().await;
    let radio = "http://radio.invalid/live";
    // the queue can hold a song of the library under another id
    server.state.engine.enqueue_all(vec![
        server.track("Alpha/First Light/01 Song 1.flac"),
        auris_core::Track::new(radio.into(), "http".into()),
    ]);
    c.ok("save Mix").await;
    c.ok(&format!("playlistadd Mix \"{radio}\"")).await;
    assert_eq!(songs(&mut c, "Mix").await, [S1, radio, radio]);
    assert_eq!(library.track_count(), 6);
    let song = format!(
        "src://{}/Alpha/First Light/01 Song 1.flac",
        server.source_id
    );
    assert_eq!(library.get_by_uri(&song).unwrap().album, "First Light");
}

#[tokio::test]
async fn songs_are_added_moved_and_removed_by_their_place_1096() {
    let server = filled();
    let mut c = server.client().await;

    mix(&mut c, &[S1, S2, S1]).await;
    assert_eq!(songs(&mut c, "Mix").await, [S1, S2, S1]);
    c.ok(&format!("playlistadd Mix \"{S3}\" 1")).await;
    assert_eq!(songs(&mut c, "Mix").await, [S1, S3, S2, S1]);
    let ack = c.ack(&format!("playlistadd Mix \"{S3}\" 9")).await;
    assert_eq!(ack, "ACK [2@0] {playlistadd} Bad position");
    let ack = c.ack("playlistadd Mix Music/none.flac").await;
    assert_eq!(ack, "ACK [50@0] {playlistadd} No such directory");

    c.ok("playlistmove Mix 0 2").await;
    assert_eq!(songs(&mut c, "Mix").await, [S3, S2, S1, S1]);
    c.ok("playlistmove Mix 0:2 1").await;
    assert_eq!(songs(&mut c, "Mix").await, [S1, S3, S2, S1]);
    for wrong in ["0 4", "4 0", "0:2 3", "0:9 1"] {
        let ack = c.ack(&format!("playlistmove Mix {wrong}")).await;
        assert_eq!(ack, "ACK [2@0] {playlistmove} Bad range", "{wrong}");
    }
    let ack = c.ack("playlistmove Mix 2: 0").await;
    assert!(ack.ends_with("Open-ended range not supported"), "{ack}");

    c.ok("playlistdelete Mix 0").await;
    assert_eq!(songs(&mut c, "Mix").await, [S3, S2, S1]);
    let ack = c.ack("playlistdelete Mix 3").await;
    assert_eq!(ack, "ACK [2@0] {playlistdelete} Bad song index");
    c.ok("playlistdelete Mix 1:9").await;
    assert_eq!(songs(&mut c, "Mix").await, [S3]);
    assert_eq!(songs(&mut c, "Mix").await.len(), 1);

    // a folder gives all its songs
    c.ok("playlistadd Mix \"Music/Alpha/First Light\" 0").await;
    assert_eq!(songs(&mut c, "Mix").await, [S1, S2, S3]);
    let some = c.values("listplaylist Mix 1:", "file").await;
    assert_eq!(some, [S2, S3]);
    let one = c.ok("listplaylistinfo Mix 2").await;
    assert_eq!(values(&one, "Title"), ["Song 3"]);
    c.ok("playlistclear Mix").await;
    assert!(songs(&mut c, "Mix").await.is_empty());
    assert_eq!(names(&mut c).await, ["Mix"]);
}

/// A client does not see it: the places it sends do not count it.
#[tokio::test]
async fn a_track_that_left_the_library_has_no_place_and_stays_1096() {
    let server = filled();
    let library = &server.state.library;
    let id = |title: &str| {
        let all = library.tracks();
        all.into_iter().find(|t| t.title == title).unwrap().id
    };
    let (one, two, three) = (id("Song 1"), id("Song 2"), id("Song 3"));
    let gone = || "gone".to_string();
    let ids = vec![gone(), one.clone(), gone(), two.clone(), three.clone()];
    library.create_playlist("Mix", ids).unwrap();
    let mut c = server.client().await;

    let kept = || library.playlists()[0].track_ids.clone();
    c.ok("playlistdelete Mix 1").await;
    assert_eq!(kept(), [gone(), one.clone(), gone(), three.clone()]);
    c.ok("playlistmove Mix 1 0").await;
    assert_eq!(songs(&mut c, "Mix").await, [S3, S1]);
    c.ok(&format!("playlistadd Mix \"{S2}\" 1")).await;
    assert_eq!(songs(&mut c, "Mix").await, [S3, S2, S1]);
    assert_eq!(kept().iter().filter(|id| **id == "gone").count(), 2);
    let ack = c.ack("playlistdelete Mix 3").await;
    assert!(ack.ends_with("Bad song index"), "{ack}");
}

#[tokio::test]
async fn names_follow_the_rules_of_mpd_1096() {
    let server = filled();
    let mut c = server.client().await;
    c.ok("save One").await;
    c.ok("save Two").await;

    for wrong in [
        "save a/b",
        "save \"\"",
        "rename One a/b",
        "rename One \" \"",
        "rm a/b",
        &format!("playlistadd a/b \"{S1}\""),
        "searchaddpl a/b artist alpha",
    ] {
        let word = wrong.split(' ').next().unwrap();
        let ack = c.ack(wrong).await;
        assert_eq!(ack, format!("ACK [2@0] {{{word}}} Bad playlist name"));
    }
    for absent in [
        "listplaylist No",
        "listplaylist a/b",
        "listplaylistinfo No",
        "playlistlength No",
        "load No",
        "rm No",
        "rename No Three",
        "playlistclear No",
        "playlistdelete No 0",
        "playlistmove No 0 1",
    ] {
        let word = absent.split(' ').next().unwrap();
        let ack = c.ack(absent).await;
        assert_eq!(ack, format!("ACK [50@0] {{{word}}} No such playlist"));
    }
    for taken in ["rename One Two", "rename One One", "rename No Two"] {
        let ack = c.ack(taken).await;
        assert!(ack.starts_with("ACK [56@0] {rename} "), "{ack}");
    }
    c.ok("rename One \"  Été \\\"3\\\" \"").await;
    assert_eq!(names(&mut c).await, ["Été \"3\"", "Two"]);
    c.ok("rm \"Été \\\"3\\\"\"").await;
    c.ok("rm Two").await;
    assert!(names(&mut c).await.is_empty());
}

/// The web page allows both: an app must not open or remove another playlist
/// than the one it shows.
#[tokio::test]
async fn playlists_of_the_web_page_are_told_apart_1096() {
    let server = filled();
    let library = &server.state.library;
    let ids: Vec<String> = library.tracks().into_iter().map(|t| t.id).collect();
    let first = library.create_playlist("Mix", vec![]).unwrap();
    // the date is in seconds: an older one, written as a restore does
    let older = auris_core::Playlist {
        created_at: first.created_at - 10,
        ..first.clone()
    };
    restore_playlists(library, &[older]);
    library.create_playlist("Mix", ids.clone()).unwrap();
    library.create_playlist("AC∕DC", ids[..2].to_vec()).unwrap();
    let slash = library.create_playlist("AC/DC", ids[..1].to_vec()).unwrap();
    let newer = auris_core::Playlist {
        created_at: slash.created_at + 10,
        ..slash
    };
    restore_playlists(library, &[newer]);
    let mut c = server.client().await;

    // an app takes a `/` for a folder, and then shows no playlist at all
    let shown = ["AC∕DC", "AC∕DC (2)", "Mix", "Mix (2)"];
    assert_eq!(names(&mut c).await, shown);
    assert_eq!(c.values("lsinfo", "playlist").await, shown);
    assert_eq!(songs(&mut c, "AC∕DC").await.len(), 2);
    assert_eq!(songs(&mut c, "AC∕DC (2)").await.len(), 1);
    assert!(songs(&mut c, "Mix").await.is_empty());
    assert_eq!(songs(&mut c, "Mix (2)").await.len(), 5);
    let ack = c.ack("save \"Mix (2)\"").await;
    assert!(ack.starts_with("ACK [56@0]"), "{ack}");
    c.ok("rm \"Mix (2)\"").await;
    assert!(library.playlist(&first.id).is_some());
    // the real name still leads to its own playlist
    assert_eq!(songs(&mut c, "AC/DC").await.len(), 1);
    c.ok("rename AC/DC ACDC").await;
    assert_eq!(names(&mut c).await, ["ACDC", "AC∕DC", "Mix"]);
    assert_eq!(songs(&mut c, "AC∕DC").await.len(), 2);
}

/// M.A.L.P. overwrites a playlist with `rm` then `save`, by the name it shows.
#[tokio::test]
async fn a_playlist_with_a_slash_is_overwritten_by_its_shown_name_1096() {
    let server = filled();
    let library = &server.state.library;
    library.create_playlist("AC/DC été", vec![]).unwrap();
    let mut c = server.client().await;
    c.ok(&format!("add \"{S1}\"")).await;

    let ack = c.ack("save \"AC∕DC été\"").await;
    assert_eq!(ack, "ACK [56@0] {save} Playlist already exists");
    c.ok("rm \"AC∕DC été\"").await;
    c.ok("save \"AC∕DC été\"").await;
    assert_eq!(names(&mut c).await, ["AC∕DC été"]);
    assert_eq!(songs(&mut c, "AC∕DC été").await, [S1]);
    assert_eq!(library.playlists().len(), 1);
}

#[tokio::test]
async fn the_songs_of_a_smart_playlist_cannot_be_edited_1096() {
    let server = filled();
    let rules = SmartRules {
        match_all: true,
        rules: Vec::new(),
        sort: None,
        limit: None,
    };
    let library = &server.state.library;
    library.create_smart_playlist("Auto", rules).unwrap();
    let mut c = server.client().await;
    c.ok(&format!("add \"{S1}\"")).await;

    assert_eq!(names(&mut c).await, ["Auto"]);
    let before = songs(&mut c, "Auto").await;
    for edit in [
        "save Auto append",
        "save Auto replace",
        "playlistadd Auto http://radio.invalid/live",
        "searchaddpl Auto artist alpha",
        "playlistdelete Auto 0",
        "playlistmove Auto 0 1",
        "playlistclear Auto",
    ] {
        let word = edit.split(' ').next().unwrap();
        let why = "The songs of a smart playlist come from its rules";
        assert_eq!(c.ack(edit).await, format!("ACK [4@0] {{{word}}} {why}"));
    }
    assert_eq!(songs(&mut c, "Auto").await, before);
    // a refusal adds nothing to the library
    assert_eq!(library.track_count(), 5);
    // the name and the playlist are the user's, as in Subsonic
    c.ok("rename Auto Mine").await;
    assert!(library.playlists()[0].rules.is_some());
    c.ok("rm Mine").await;
}

#[tokio::test]
async fn matches_are_added_to_a_playlist_1096() {
    let server = filled();
    let mut c = server.client().await;

    c.ok("searchaddpl Mix artist nobody").await;
    assert!(names(&mut c).await.is_empty());
    c.ok("searchaddpl Mix artist ZED").await;
    assert_eq!(songs(&mut c, "Mix").await.len(), 2);
    c.ok("searchaddpl Mix \"(Album == \\\"First Light\\\")\" sort -Track window 0:1 position 0")
        .await;
    let now = songs(&mut c, "Mix").await;
    assert_eq!((now.len(), &*now[0]), (3, S2));
    assert!(now.contains(&LOOSE.to_string()));
    let ack = c.ack("searchaddpl Mix artist zed position 9").await;
    assert_eq!(ack, "ACK [2@0] {searchaddpl} Bad position");
    let ack = c.ack("searchaddpl Mix foo zed").await;
    assert_eq!(ack, "ACK [2@0] {searchaddpl} Unknown filter type");
}

#[tokio::test]
async fn a_playlist_is_loaded_at_a_place_of_the_queue_1096() {
    let server = filled();
    let mut c = server.client().await;
    mix(&mut c, &[S1, S2, S3]).await;
    c.ok(&format!("add \"{LOOSE}\"")).await;
    c.ok(&format!("add \"{LOOSE}\"")).await;

    c.ok("load Mix 1:3 1").await;
    let queue = c.values("playlistinfo", "file").await;
    assert_eq!(queue, [LOOSE, S2, S3, LOOSE]);
    let ack = c.ack("load Mix 0:1 9").await;
    assert!(ack.starts_with("ACK [2@0] {load} "), "{ack}");
    let ack = c.ack("load Mix 0:1 +0").await;
    assert_eq!(ack, "ACK [55@0] {load} No current song");
    // past the end: nothing, and no error
    c.ok("load Mix 7:").await;
    assert_eq!(c.values("playlistinfo", "file").await.len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn additions_of_several_apps_are_all_kept_and_told_1096() {
    let server = filled();
    let mut waiting = server.client().await;
    waiting.send("idle stored_playlist").await;
    assert!(waiting.silent(200).await);

    // all create it: one playlist, not one each
    let mut apps = Vec::new();
    for _ in 0..8 {
        let mut c = server.client().await;
        apps.push(tokio::spawn(async move { mix(&mut c, &[S1; 5]).await }));
    }
    for app in apps {
        app.await.unwrap();
    }
    assert_eq!(waiting.answer().await, ["changed: stored_playlist", "OK"]);
    let all = server.state.library.playlists();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].track_ids.len(), 40);
}

#[tokio::test]
async fn every_new_command_is_announced_and_guarded_1096() {
    let server = filled();
    let mut c = server.client().await;
    let known = c.values("commands", "command").await;
    server.state.settings.write().unwrap().system.access_token = Some("secret".into());
    let mut guest = server.client().await;
    for (command, args) in [
        ("albumart", "x 0"),
        ("playlistadd", "x y"),
        ("playlistclear", "x"),
        ("playlistdelete", "x 0"),
        ("playlistlength", "x"),
        ("playlistmove", "x 0 1"),
        ("readpicture", "x 0"),
        ("rename", "x y"),
        ("rm", "x"),
        ("save", "x"),
        ("searchaddpl", "x artist y"),
    ] {
        assert!(known.iter().any(|k| k == command), "{command}");
        let ack = guest.ack(&format!("{command} {args}")).await;
        assert!(ack.starts_with("ACK [4@0]"), "{ack}");
    }
    assert!(server.state.library.playlists().is_empty());
}
