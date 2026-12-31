//! The MPD protocol itself: lists of commands, quotes, errors and limits (#1096).

mod mpd_common;

use mpd_common::{Client, server};

#[tokio::test]
async fn a_list_answers_each_command_and_then_ok_1096() {
    let server = server();
    let mut c = server.client().await;

    let out = c
        .run("command_list_ok_begin\nping\nsetvol 10\ngetvol\ncommand_list_end")
        .await;
    assert_eq!(out, ["list_OK", "list_OK", "volume: 10", "list_OK", "OK"]);

    let out = c
        .run("command_list_begin\nping\ngetvol\ncommand_list_end")
        .await;
    assert_eq!(out, ["volume: 10", "OK"]);

    let out = c.run("command_list_begin\ncommand_list_end").await;
    assert_eq!(out, ["OK"]);
}

#[tokio::test]
async fn a_list_stops_at_its_first_error_and_says_which_1096() {
    let server = server();
    let mut c = server.client().await;

    let out = c
        .run("command_list_ok_begin\nsetvol 10\nfoobar\nsetvol 20\ncommand_list_end")
        .await;
    assert_eq!(out, ["list_OK", r#"ACK [5@1] {} unknown command "foobar""#]);
    assert_eq!(c.values("getvol", "volume").await, ["10"]);
}

#[tokio::test]
async fn the_token_guards_every_command_of_a_list_1096() {
    let server = server();
    server.state.settings.write().unwrap().system.access_token = Some("secret".into());
    let mut c = server.client().await;

    let out = c
        .run("command_list_begin\nsetvol 10\ncommand_list_end")
        .await;
    assert!(out[0].starts_with("ACK [4@0] {setvol}"), "{out:?}");
    assert_eq!(server.state.engine.state().volume, 50);

    let out = c
        .run("command_list_begin\npassword secret\nsetvol 10\ncommand_list_end")
        .await;
    assert_eq!(out, ["OK"]);
}

#[tokio::test]
async fn a_list_that_grows_too_large_closes_the_connection_1096() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let server = server();
    let sock = tokio::net::TcpStream::connect(("127.0.0.1", server.port))
        .await
        .unwrap();
    let (rd, mut wr) = sock.into_split();
    let mut lines = BufReader::new(rd).lines();
    lines.next_line().await.unwrap();

    // 3 MB of commands, never ended: the server hangs up before the end
    let writing = tokio::spawn(async move {
        let _ = wr.write_all(b"command_list_begin\n").await;
        let chunk = "ping\n".repeat(10_000);
        for _ in 0..60 {
            if wr.write_all(chunk.as_bytes()).await.is_err() {
                return true;
            }
        }
        // still open: ask for an answer
        let _ = wr.write_all(b"command_list_end\n").await;
        false
    });
    let next = tokio::time::timeout(std::time::Duration::from_secs(10), lines.next_line())
        .await
        .expect("the connection stays open");
    assert!(matches!(next, Ok(None) | Err(_)), "{next:?}");
    let _ = writing.await;
}

#[tokio::test]
async fn no_more_than_100_clients_at_once_1096() {
    let server = server();
    let mut clients = Vec::new();
    for _ in 0..100 {
        clients.push(server.client().await);
    }
    let sock = tokio::net::TcpStream::connect(("127.0.0.1", server.port))
        .await
        .unwrap();
    use tokio::io::AsyncReadExt;
    let mut sock = sock;
    let mut greeting = [0u8; 8];
    let n = tokio::time::timeout(std::time::Duration::from_secs(5), sock.read(&mut greeting))
        .await
        .expect("refused at once");
    assert!(matches!(n, Ok(0) | Err(_)), "the 101st was served");

    // a place freed is taken again
    clients.pop().unwrap().leave().await;
    for _ in 0..50 {
        let mut sock = tokio::net::TcpStream::connect(("127.0.0.1", server.port))
            .await
            .unwrap();
        if matches!(sock.read(&mut greeting).await, Ok(n) if n > 0) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("no place after a client left");
}

#[tokio::test]
async fn quotes_and_backslashes_are_read_and_values_sent_as_they_are_1096() {
    let server = server();
    server.fill();
    let mut c = server.client().await;

    let out = c.ok(r#"find album "Say \"Yes\" \\ No""#).await;
    assert_eq!(
        mpd_common::values(&out, "Album"),
        [r#"Say "Yes" \ No"#],
        "{out:?}"
    );
    // a line break in a tag becomes a space
    assert_eq!(mpd_common::values(&out, "Title"), ["Two Lines"]);
    // the same value inside a filter expression is escaped twice
    let out = c
        .ok(r#"find "(Album == \"Say \\\"Yes\\\" \\\\ No\")""#)
        .await;
    assert_eq!(mpd_common::values(&out, "Title"), ["Two Lines"], "{out:?}");

    let ack = c.ack(r#"find album "unended"#).await;
    assert!(ack.starts_with("ACK [2@0] {find}"), "{ack}");
}

#[tokio::test]
async fn errors_are_in_english_with_the_codes_of_mpd_1096() {
    let server = server();
    let mut c = server.client().await;
    for (command, answer) in [
        ("foobar", r#"ACK [5@0] {} unknown command "foobar""#),
        ("setvol x", "ACK [2@0] {setvol} Integer expected: x"),
        (
            "setvol",
            r#"ACK [2@0] {setvol} wrong number of arguments for "setvol""#,
        ),
        ("load nope", "ACK [50@0] {load} No such playlist"),
        ("add nope", "ACK [50@0] {add} No such directory"),
        (
            "add src://nope/a.flac",
            "ACK [50@0] {add} No such directory",
        ),
        ("lsinfo nope", "ACK [50@0] {lsinfo} No such directory"),
        ("deleteid 999", "ACK [50@0] {deleteid} No such song"),
        ("playlistinfo 5", "ACK [2@0] {playlistinfo} Bad song index"),
        ("seekcur 1", "ACK [55@0] {seekcur} Not playing"),
        ("find foo bar", "ACK [2@0] {find} Unknown filter type"),
        (
            "find album",
            "ACK [2@0] {find} Incorrect number of filter arguments",
        ),
        ("password x", "OK"),
    ] {
        let out = c.run(command).await;
        assert_eq!(out.last().map(String::as_str), Some(answer), "{command}");
    }
}

/// What a web page can make a browser send to the port.
#[tokio::test]
async fn an_http_request_runs_nothing_1096() {
    let server = server();
    let mut c = server.client().await;
    c.send("POST / HTTP/1.1\r\nHost: x\r\n\r\nsetvol 10").await;
    while c.line().await.is_some() {}
    assert_eq!(server.state.engine.state().volume, 50);
}

#[tokio::test]
async fn close_answers_nothing_1096() {
    let server = server();
    let mut c = Client::connect(server.port).await;
    c.send("close").await;
    assert_eq!(c.line().await, None);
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
