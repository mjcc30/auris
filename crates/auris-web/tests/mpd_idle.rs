//! `idle`: a client waits until something changes (#1096).

mod mpd_common;

use mpd_common::{Client, server};

async fn changed(c: &mut Client) -> Vec<String> {
    let mut out = c.answer().await;
    assert_eq!(out.pop().as_deref(), Some("OK"), "{out:?}");
    mpd_common::values(&out, "changed")
}

#[tokio::test]
async fn idle_waits_for_a_change_and_names_it_1096() {
    let server = server();
    let (mut waiting, mut other) = (server.client().await, server.client().await);

    waiting.send("idle").await;
    assert!(waiting.silent(700).await, "idle answered without a change");
    other.ok("setvol 10").await;
    assert_eq!(changed(&mut waiting).await, ["mixer"]);
}

#[tokio::test]
async fn idle_wakes_only_for_what_it_asked_and_keeps_the_rest_1096() {
    let server = server();
    let (mut waiting, mut other) = (server.client().await, server.client().await);

    waiting.send("idle options").await;
    other.ok("setvol 10").await;
    assert!(waiting.silent(500).await, "a volume is not an option");
    other.ok("repeat 1").await;
    assert_eq!(changed(&mut waiting).await, ["options"]);

    // the volume changed while nobody asked for it: still to be told
    waiting.send("idle").await;
    assert_eq!(changed(&mut waiting).await, ["mixer"]);
    waiting.send("idle").await;
    assert!(waiting.silent(500).await, "told twice");
}

#[tokio::test]
async fn changes_made_between_two_idle_are_not_lost_1096() {
    let server = server();
    server.fill();
    let (mut waiting, mut other) = (server.client().await, server.client().await);

    other.ok("add \"Music/Zed\"").await;
    other.ok("random 1").await;
    let mut got = Vec::new();
    for _ in 0..2 {
        if got.contains(&"playlist".to_string()) && got.contains(&"options".to_string()) {
            break;
        }
        waiting.send("idle").await;
        got.extend(changed(&mut waiting).await);
    }
    assert!(got.contains(&"playlist".to_string()), "{got:?}");
    assert!(got.contains(&"options".to_string()), "{got:?}");
}

#[tokio::test]
async fn noidle_ends_the_wait_and_the_connection_goes_on_1096() {
    let server = server();
    let mut c = server.client().await;

    c.send("idle").await;
    assert!(c.silent(300).await);
    assert_eq!(c.run("noidle").await, ["OK"]);
    assert_eq!(c.values("getvol", "volume").await, ["50"]);
    // outside idle it says nothing
    c.send("noidle").await;
    assert_eq!(c.values("getvol", "volume").await, ["50"]);
}

#[tokio::test]
async fn another_command_while_waiting_closes_the_connection_1096() {
    let server = server();
    let mut c = server.client().await;
    c.send("idle").await;
    c.send("status").await;
    assert_eq!(c.line().await, None);
}

#[tokio::test]
async fn the_library_wakes_the_clients_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;

    c.send("idle stored_playlist database update").await;
    server
        .state
        .library
        .create_playlist("Mine", Vec::new())
        .unwrap();
    assert_eq!(changed(&mut c).await, ["stored_playlist"]);

    c.send("idle database").await;
    let source = server.source_id.clone();
    server.state.library.purge_source(&source).unwrap();
    assert_eq!(changed(&mut c).await, ["database"]);

    c.send("idle update").await;
    server.state.library.scan_source(&source).unwrap();
    assert_eq!(changed(&mut c).await, ["update"]);
}

#[tokio::test]
async fn the_player_and_the_outputs_wake_the_clients_1096() {
    let server = server();
    server.fill();
    let (mut waiting, mut other) = (server.client().await, server.client().await);
    other.ok("add \"Music/Alpha\"").await;

    waiting.send("idle output").await;
    other.ok("toggleoutput 0").await;
    assert_eq!(changed(&mut waiting).await, ["output"]);

    waiting.send("idle player").await;
    other.ok("play 1").await;
    assert_eq!(changed(&mut waiting).await, ["player"]);
}

#[tokio::test]
async fn switching_mpd_off_ends_a_waiting_client_1096() {
    let server = server();
    let mut c = server.client().await;
    c.send("idle").await;
    assert!(c.silent(300).await);
    server.state.apply_mpd(false);
    assert_eq!(c.line().await, None);
}

/// The lock and the signal come from two branches: neither may lose the other.
#[tokio::test(flavor = "multi_thread")]
async fn additions_made_together_are_all_kept_and_told_1096() {
    let server = server();
    let lib = server.state.library.clone();
    let mut c = server.client().await;
    // a change of the library made before the server follows it is not told: a
    // volume always is, and shows that it does
    c.ok("setvol 10").await;
    c.send("idle mixer").await;
    assert_eq!(changed(&mut c).await, ["mixer"]);

    // told before the silence: it can be counted late on a busy machine (#1115)
    let id = lib.create_playlist("Mine", Vec::new()).unwrap().id;
    c.send("idle stored_playlist").await;
    assert_eq!(changed(&mut c).await, ["stored_playlist"]);
    c.send("idle stored_playlist").await;
    assert!(c.silent(300).await, "told twice");
    let adding: Vec<_> = (0..8)
        .map(|thread| {
            let (lib, id) = (lib.clone(), id.clone());
            tokio::task::spawn_blocking(move || {
                for n in 0..5 {
                    let song = vec![format!("{thread}-{n}")];
                    lib.add_to_playlist(&id, song).unwrap();
                }
            })
        })
        .collect();
    for a in adding {
        a.await.unwrap();
    }
    assert_eq!(changed(&mut c).await, ["stored_playlist"]);
    assert_eq!(lib.playlist(&id).unwrap().0.track_ids.len(), 40);

    // every write tells once, whatever it is
    let mut told = lib.changes();
    let before = told.borrow_and_update().playlists;
    let stored = lib.playlists();
    lib.update_playlist(&id, Some("New"), None, None).unwrap();
    mpd_common::restore_playlists(&lib, &stored);
    assert!(lib.delete_playlist(&id).unwrap());
    assert!(!lib.delete_playlist(&id).unwrap());
    assert_eq!(told.borrow_and_update().playlists, before + 3);
}
