//! The queue as MPD apps see and edit it (#1096).

mod mpd_common;

use mpd_common::{Client, server, values};

const S1: &str = "Music/Alpha/First Light/01 Song 1.flac";
const S2: &str = "Music/Alpha/First Light/02 Song 2.flac";
const S3: &str = "Music/Alpha/Second Wind/01 Song 3.flac";

async fn files(c: &mut Client) -> Vec<String> {
    c.values("playlistinfo", "file").await
}

async fn ids(c: &mut Client) -> Vec<u32> {
    let ids = c.values("playlistinfo", "Id").await;
    ids.iter().map(|i| i.parse().expect("a number")).collect()
}

async fn version(c: &mut Client) -> u32 {
    c.values("status", "playlist").await[0].parse().unwrap()
}

#[tokio::test]
async fn an_entry_keeps_its_number_and_the_version_grows_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;

    c.ok("add \"Music/Alpha\"").await;
    assert_eq!(files(&mut c).await, [S1, S2, S3]);
    let before = ids(&mut c).await;
    let v1 = version(&mut c).await;

    c.ok("move 0 2").await;
    assert_eq!(files(&mut c).await, [S2, S3, S1]);
    assert_eq!(ids(&mut c).await, [before[1], before[2], before[0]]);
    let v2 = version(&mut c).await;
    assert!(v2 > v1, "{v1} then {v2}");

    // the same song once more: another number
    let added = c.values(&format!("addid \"{S1}\""), "Id").await;
    let added: u32 = added[0].parse().unwrap();
    assert!(!before.contains(&added));

    let now = version(&mut c).await;
    let nothing = c.ok(&format!("plchanges {now}")).await;
    assert!(nothing.is_empty(), "{nothing:?}");
    let all = c.ok(&format!("plchanges {v1}")).await;
    assert_eq!(values(&all, "file").len(), 4);
    let posid = c.ok(&format!("plchangesposid {v2}")).await;
    assert_eq!(values(&posid, "cpos"), ["0", "1", "2", "3"]);
    assert_eq!(values(&posid, "Id").len(), 4);
    assert!(values(&posid, "file").is_empty());

    let one = c.ok(&format!("playlistid {added}")).await;
    assert_eq!(values(&one, "Pos"), ["3"]);
    c.ok(&format!("deleteid {added}")).await;
    assert_eq!(files(&mut c).await.len(), 3);
}

#[tokio::test]
async fn a_file_added_by_its_address_keeps_its_tags_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;
    let old = format!(
        "src://{}/Alpha/First Light/01 Song 1.flac",
        server.source_id
    );

    c.ok(&format!("add \"{old}\"")).await;
    c.ok(&format!("add \"{S3}\"")).await;
    let queue = c.ok("playlistinfo").await;
    assert_eq!(values(&queue, "file"), [S1, S3]);
    assert_eq!(values(&queue, "Album"), ["First Light", "Second Wind"]);
    assert_eq!(values(&queue, "Time"), ["20", "20"]);
    assert_eq!(values(&queue, "Pos"), ["0", "1"]);

    // at a position
    c.ok(&format!("addid \"{S2}\" 1")).await;
    assert_eq!(files(&mut c).await, [S1, S2, S3]);
    let ack = c.ack(&format!("addid \"{S2}\" 9")).await;
    assert_eq!(ack, "ACK [2@0] {addid} Bad song index");
    // a web address is a song of its own
    c.ok("add \"http://radio.invalid/live\"").await;
    assert_eq!(files(&mut c).await[3], "http://radio.invalid/live");
}

#[tokio::test]
async fn an_edit_does_not_copy_the_tracks_of_the_queue_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;
    c.ok("add Music").await;
    // a track that is moved keeps the text it holds, a copy has its own
    let held = || {
        let queue = server.state.engine.state().queue;
        let mut at: Vec<_> = queue.iter().map(|t| t.uri.as_ptr() as usize).collect();
        at.sort_unstable();
        at
    };
    for command in [format!("add \"{S1}\""), "move 0 2".into()] {
        // another reader may hold the queue at that moment: not each time
        let mut kept = false;
        for _ in 0..10 {
            let before = held();
            c.ok(&command).await;
            let after = held();
            kept |= before.iter().all(|at| after.contains(at));
        }
        assert!(kept, "{command} copies the queue");
    }
}

#[tokio::test]
async fn a_missing_file_is_refused_and_not_recorded_1096() {
    let server = server();
    server.fill();
    std::fs::write(server.music.join("new.flac"), b"x").unwrap();
    let mut c = server.client().await;
    let id = &server.source_id;

    for gone in [format!("src://{id}/gone.flac"), "Music/gone.flac".into()] {
        let ack = c.ack(&format!("add \"{gone}\"")).await;
        assert_eq!(ack, "ACK [50@0] {add} No such directory");
    }
    assert_eq!(server.state.library.track_count(), 5);
    assert!(files(&mut c).await.is_empty());
    // a file not scanned yet is there
    c.ok(&format!("add \"src://{id}/new.flac\"")).await;
    assert_eq!(files(&mut c).await, ["Music/new.flac"]);
}

#[tokio::test]
async fn ranges_swap_and_shuffle_edit_the_queue_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;
    c.ok("add Music").await;
    let all = files(&mut c).await;
    assert_eq!(all.len(), 5);

    let some = c.values("playlistinfo 1:3", "file").await;
    assert_eq!(some, all[1..3]);
    let tail = c.values("playlistinfo 3:", "file").await;
    assert_eq!(tail, all[3..]);
    c.ok("move 0:2 3").await;
    assert_eq!(
        files(&mut c).await,
        [&all[2], &all[3], &all[4], &all[0], &all[1]].map(String::clone)
    );
    c.ok("swap 0 4").await;
    assert_eq!(files(&mut c).await[0], all[1]);
    let before = ids(&mut c).await;
    c.ok(&format!("swapid {} {}", before[0], before[4])).await;
    assert_eq!(files(&mut c).await[0], all[2]);
    c.ok("delete 1:4").await;
    assert_eq!(files(&mut c).await.len(), 2);
    assert!(c.ack("delete 7").await.ends_with("Bad song index"));

    c.ok("clear").await;
    c.ok("add Music").await;
    let mut before = ids(&mut c).await;
    c.ok("shuffle").await;
    let mut after = ids(&mut c).await;
    before.sort_unstable();
    after.sort_unstable();
    assert_eq!(before, after);
}

#[tokio::test]
async fn the_queue_is_searched_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;
    c.ok("add Music").await;

    let found = c.ok("playlistfind albumartist Zed").await;
    assert_eq!(values(&found, "Pos"), ["3", "4"]);
    assert!(c.ok("playlistfind albumartist zed").await.is_empty());
    let found = c.ok("playlistsearch title song").await;
    assert_eq!(values(&found, "Pos").len(), 4);
    let found = c.ok(&format!("playlistfind file \"{S2}\"")).await;
    assert_eq!(values(&found, "Pos"), ["1"]);
}

#[tokio::test]
async fn single_repeat_and_volume_mean_what_they_do_in_mpd_1096() {
    let server = server();
    let mut c = server.client().await;
    async fn modes(c: &mut Client) -> (String, String) {
        let st = c.ok("status").await;
        (
            values(&st, "repeat")[0].clone(),
            values(&st, "single")[0].clone(),
        )
    }
    let pair = |r: &str, s: &str| (r.to_string(), s.to_string());

    c.ok("single oneshot").await;
    assert_eq!(modes(&mut c).await, pair("0", "oneshot"));
    c.ok("single 1").await;
    assert_eq!(modes(&mut c).await, pair("0", "1"));
    c.ok("repeat 1").await;
    assert_eq!(modes(&mut c).await, pair("1", "1"));
    c.ok("repeat 0").await;
    assert_eq!(modes(&mut c).await, pair("0", "1"));
    c.ok("single 0").await;
    c.ok("repeat 1").await;
    assert_eq!(modes(&mut c).await, pair("1", "0"));

    // `volume` moves it, `setvol` sets it
    c.ok("setvol 40").await;
    c.ok("volume +0").await;
    assert_eq!(c.values("getvol", "volume").await, ["40"]);
    c.ok("volume -15").await;
    assert_eq!(c.values("getvol", "volume").await, ["25"]);
}

#[tokio::test]
async fn a_stored_playlist_is_read_and_loaded_after_the_queue_1096() {
    let server = server();
    server.fill();
    let lib = &server.state.library;
    let ids: Vec<String> = lib
        .tracks()
        .into_iter()
        .filter(|t| t.album == "First Light")
        .map(|t| t.id)
        .collect();
    lib.create_playlist("Big \"2\"", ids).unwrap();
    let mut c = server.client().await;

    let listed = c.ok("listplaylists").await;
    assert_eq!(values(&listed, "playlist"), [r#"Big "2""#]);
    assert_eq!(values(&listed, "Last-Modified").len(), 1);
    let name = r#""Big \"2\"""#;
    let mut content = c.values(&format!("listplaylist {name}"), "file").await;
    content.sort();
    assert_eq!(content, [S1, S2]);
    let info = c.ok(&format!("listplaylistinfo {name}")).await;
    assert_eq!(values(&info, "Album").len(), 2);
    assert!(values(&info, "Id").is_empty());

    c.ok(&format!("add \"{S3}\"")).await;
    c.ok(&format!("load {name}")).await;
    assert_eq!(files(&mut c).await.len(), 3);
    assert_eq!(files(&mut c).await[0], S3);
    c.ok("clear").await;
    c.ok(&format!("load {name} 1:2")).await;
    assert_eq!(files(&mut c).await.len(), 1);
}
