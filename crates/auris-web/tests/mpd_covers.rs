//! Covers asked by MPD apps, in pieces (#1096). The refusals are those of a real
//! MPD 0.24.4 to the same commands.

mod mpd_common;

use mpd_common::{Client, Server, server, values};

const S1: &str = "Music/Alpha/First Light/01 Song 1.flac";
const S3: &str = "Music/Alpha/Second Wind/01 Song 3.flac";

/// A PNG by its first bytes, and all different after.
fn picture(len: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend((0u32..).flat_map(u32::to_le_bytes).take(len - 8));
    bytes
}

/// The small library, with a picture for the first song.
fn with_picture(bytes: &[u8]) -> Server {
    let server = server();
    server.fill();
    let library = &server.state.library;
    let uri = format!(
        "src://{}/Alpha/First Light/01 Song 1.flac",
        server.source_id
    );
    let song = library.get_by_uri(&uri).unwrap();
    library.put_cover(&song.id, bytes).unwrap();
    server
}

/// The whole picture, asked as an app does.
async fn download(c: &mut Client, command: &str, song: &str) -> (Vec<u8>, usize) {
    let (mut got, mut pieces) = (Vec::new(), 0);
    loop {
        let ask = format!("{command} \"{song}\" {}", got.len());
        let (lines, bytes) = c.binary(&ask).await;
        let size: usize = values(&lines, "size")[0].parse().unwrap();
        got.extend(bytes);
        pieces += 1;
        if got.len() >= size {
            return (got, pieces);
        }
    }
}

#[tokio::test]
async fn a_picture_comes_whole_in_pieces_of_the_size_asked_1096() {
    let bytes = picture(20_000);
    let server = with_picture(&bytes);
    let mut c = server.client().await;

    for command in ["albumart", "readpicture"] {
        // 8192 bytes, as MPD
        assert!(download(&mut c, command, S1).await == (bytes.clone(), 3));
    }
    let (lines, piece) = c.binary(&format!("albumart \"{S1}\" 16384")).await;
    assert_eq!(lines, ["size: 20000", "binary: 3616"]);
    assert!(piece == bytes[16384..]);
    let (lines, _) = c.binary(&format!("readpicture \"{S1}\" 16384")).await;
    assert_eq!(lines, ["size: 20000", "type: image/png", "binary: 3616"]);

    c.ok("binarylimit 64").await;
    let (lines, piece) = c.binary(&format!("albumart \"{S1}\" 60")).await;
    assert_eq!(lines[1], "binary: 64");
    assert!(piece == bytes[60..124]);
    c.ok("binarylimit 1000000").await;
    assert!(download(&mut c, "albumart", S1).await == (bytes, 1));
    assert!(c.ack("binarylimit 63").await.ends_with("Value too small"));
    // each client has its own
    let mut other = server.client().await;
    let (lines, _) = other.binary(&format!("albumart \"{S1}\" 0")).await;
    assert_eq!(lines[1], "binary: 8192");
}

#[tokio::test]
async fn a_piece_is_never_larger_than_256_kib_1096() {
    let bytes = picture(600_000);
    let server = with_picture(&bytes);
    let mut c = server.client().await;
    c.ok("binarylimit 5000000").await;
    assert!(download(&mut c, "readpicture", S1).await == (bytes, 3));
}

#[tokio::test]
async fn what_has_no_picture_is_answered_as_mpd_does_1096() {
    let server = with_picture(&picture(100));
    let mut c = server.client().await;

    // the end of the picture is empty, past it is an error
    let (lines, piece) = c.binary(&format!("albumart \"{S1}\" 100")).await;
    assert_eq!((lines[1].as_str(), piece.len()), ("binary: 0", 0));
    for command in ["albumart", "readpicture"] {
        let ack = c.ack(&format!("{command} \"{S1}\" 101")).await;
        assert_eq!(ack, format!("ACK [2@0] {{{command}}} Bad file offset"));
        let ack = c.ack(&format!("{command} \"{S1}\" x")).await;
        assert_eq!(ack, format!("ACK [2@0] {{{command}}} Integer expected: x"));
    }
    let ack = c.ack(&format!("albumart \"{S3}\" 0")).await;
    assert_eq!(ack, "ACK [50@0] {albumart} No file exists");
    assert!(c.ok(&format!("readpicture \"{S3}\" 0")).await.is_empty());
    for unknown in ["Music/none.flac", "Music/Alpha", "http://radio.invalid/x"] {
        let ack = c.ack(&format!("albumart \"{unknown}\" 0")).await;
        assert_eq!(ack, "ACK [50@0] {albumart} No file exists");
        let ack = c.ack(&format!("readpicture \"{unknown}\" 0")).await;
        assert_eq!(ack, "ACK [50@0] {readpicture} No such song");
    }
    // in a list, the bytes stay in their place
    c.send(&format!(
        "command_list_ok_begin\nreadpicture \"{S1}\" 0\nping\ncommand_list_end"
    ))
    .await;
    let (lines, piece) = c.binary("ping").await;
    assert_eq!(lines[2..], ["binary: 100", "list_OK", "list_OK"]);
    assert_eq!(piece.len(), 100);
}
