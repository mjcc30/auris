//! Integration test of the MPD v1 server (#80): line-by-line protocol on
//! a dedicated TCP port, driven here via `dispatch_for_test` + a real TCP socket.

use std::sync::Arc;

use auris_core::{OutputMode, Source};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, mpd};

fn write_test_wav(path: &std::path::Path, secs: u32) {
    let rate = 44100u32;
    let frames = rate * secs;
    let data_len = frames * 2 * 2;
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data_len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let v =
            ((i as f32 * 440.0 * 2.0 * std::f32::consts::PI / rate as f32).sin() * 8000.0) as i16;
        w.extend_from_slice(&v.to_le_bytes());
        w.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, w).unwrap();
}

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

async fn spawn_state() -> (AppState, std::path::PathBuf, Source) {
    let root = unique_tmp("mpd");
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    write_test_wav(&music.join("t1.wav"), 2);
    write_test_wav(&music.join("t2.wav"), 3);

    let src = Source::new_local("local1", music.to_str().unwrap());
    let sources = Arc::new(SourcesManager::new(vec![src.clone()]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine, library, sources, updater, root.clone());
    (state, root, src)
}

async fn scan(state: &AppState, src: &Source) {
    state
        .library
        .scan_source(&src.id)
        .expect("scan de la source de test");
    for _ in 0..200 {
        if state.library.stats().tracks >= 2 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("scan incomplet: {:?}", state.library.stats());
}

async fn cmd(state: &AppState, line: &str) -> (String, bool) {
    mpd::dispatch_for_test(state, line).await
}

/// Waits until the queue reaches `n` tracks (enqueue is asynchronous).
async fn wait_queue(state: &AppState, n: usize) {
    for _ in 0..100 {
        if state.engine.state().queue.len() == n {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("queue non remplie: {}", state.engine.state().queue.len());
}

#[tokio::test]
async fn mpd_protocole_et_commandes() {
    let (state, _root, src) = spawn_state().await;
    scan(&state, &src).await;
    assert!(state.library.stats().tracks >= 2);

    // initial status
    let (out, ok) = cmd(&state, "status").await;
    assert!(ok, "status: {out}");
    assert!(out.contains("playlistlength: 0"), "{out}");
    assert!(out.contains("state: stop"), "{out}");
    assert!(out.contains("volume: 80"), "{out}");

    // add x2 -> playlistinfo
    let (out, ok) = cmd(&state, "add \"src://local1/t1.wav\"").await;
    assert!(ok, "{out}");
    let (out, ok) = cmd(&state, "addid \"src://local1/t2.wav\"").await;
    assert!(ok, "{out}");
    assert!(out.contains("Id: "), "addid doit renvoyer un Id: {out}");
    wait_queue(&state, 2).await;

    let (out, ok) = cmd(&state, "playlistinfo").await;
    assert!(ok);
    assert_eq!(out.matches("file: src://local1/t").count(), 2, "{out}");
    assert!(out.contains("Pos: 0"), "{out}");
    assert!(out.contains("Pos: 1"), "{out}");

    // volume
    let (_, ok) = cmd(&state, "setvol 30").await;
    assert!(ok);
    let (out, ok) = cmd(&state, "status").await;
    assert!(ok);
    assert!(out.contains("volume: 30"), "{out}");
    let (_, ok) = cmd(&state, "setvol 150").await;
    assert!(!ok, "setvol 150 doit echouer");

    // playback (without a DAC in CI playback fails but the queue advances)
    let (_, ok) = cmd(&state, "play 0").await;
    assert!(ok);
    let mut out = String::new();
    for _ in 0..100 {
        let (o, ok) = cmd(&state, "status").await;
        assert!(ok);
        out = o;
        if out.contains("song: 0") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(out.contains("song: 0"), "{out}");
    assert!(out.contains("playlistlength: 2"), "{out}");

    // currentsong
    let (out, ok) = cmd(&state, "currentsong").await;
    assert!(ok);
    assert!(out.contains("file: src://local1/t1.wav"), "{out}");

    // pause / stop / next / previous / clear
    for c in ["pause 1", "pause 0", "next", "previous", "seek 0 0.5"] {
        let (_, ok) = cmd(&state, c).await;
        assert!(ok, "{c} doit reussir");
    }
    let (_, ok) = cmd(&state, "stop").await;
    assert!(ok);
    let mut out = String::new();
    for _ in 0..100 {
        let (o, ok) = cmd(&state, "status").await;
        assert!(ok);
        out = o;
        if out.contains("state: stop") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(out.contains("state: stop"), "{out}");

    // delete + clear (with wait, clear is asynchronous)
    let (_, ok) = cmd(&state, "delete 0").await;
    assert!(ok);
    wait_queue(&state, 1).await;
    let (out, ok) = cmd(&state, "status").await;
    assert!(ok);
    assert!(out.contains("playlistlength: 1"), "{out}");
    let (_, ok) = cmd(&state, "clear").await;
    assert!(ok);
    wait_queue(&state, 0).await;
    let (out, _) = cmd(&state, "status").await;
    assert!(out.contains("playlistlength: 0"), "{out}");

    // outputs (2 outputs: local DAC + browser)
    let (out, ok) = cmd(&state, "outputs").await;
    assert!(ok);
    assert_eq!(out.matches("outputid:").count(), 3, "{out}");
    assert!(
        out.contains(
            "outputid: 2
outputname: Cast (Chromecast)
"
        ),
        "{out}"
    );

    // search / list from the scanned library
    let (out, ok) = cmd(&state, "search title wav").await;
    assert!(ok);
    assert!(out.contains("file: "), "{out}");
    let (out, ok) = cmd(&state, "list album").await;
    assert!(ok, "{out}");
    let (out, ok) = cmd(&state, "lsinfo").await;
    assert!(ok);
    assert!(out.contains("directory: local1"), "{out}");

    // various commands
    for c in [
        "ping",
        "commands",
        "notcommands",
        "tagtypes",
        "urlhandlers",
        "stats",
        "idle",
        "noidle",
    ] {
        let (_, ok) = cmd(&state, c).await;
        assert!(ok, "{c} doit reussir");
    }
    let (out, ok) = cmd(&state, "commands").await;
    assert!(ok && out.contains("command: play"), "{out}");

    // unknown command -> ACK (ok == false)
    let (_, ok) = cmd(&state, "foobar").await;
    assert!(!ok, "foobar doit echouer");
}

#[tokio::test]
async fn mpd_socket_tcp_greeting_et_ok() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (state, _root, _src) = spawn_state().await;

    // free ephemeral port
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);

    let st = state.clone();
    tokio::spawn(async move {
        mpd::serve(st, (std::net::Ipv4Addr::LOCALHOST, port).into())
            .await
            .unwrap()
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    let sock = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let (rd, mut wr) = sock.into_split();
    let mut lines = BufReader::new(rd).lines();

    // greeting
    let greeting = lines.next_line().await.unwrap().unwrap();
    assert_eq!(greeting, "OK MPD 0.24.0");

    // status -> pairs + OK
    wr.write_all(b"status\n").await.unwrap();
    let mut buf = String::new();
    loop {
        let l = lines.next_line().await.unwrap().unwrap();
        if l == "OK" {
            break;
        }
        buf.push_str(&l);
        buf.push('\n');
    }
    assert!(buf.contains("state: stop"), "{buf}");
    assert!(buf.contains("playlistlength: 0"), "{buf}");

    // unknown command -> ACK
    wr.write_all(b"foobar\n").await.unwrap();
    let ack = loop {
        let l = lines.next_line().await.unwrap().unwrap();
        if l.starts_with("ACK [") {
            break l;
        }
    };
    assert!(ack.contains("{foobar}"), "{ack}");

    // ping -> OK ; close -> disconnect
    wr.write_all(b"ping\n").await.unwrap();
    let l = lines.next_line().await.unwrap().unwrap();
    assert_eq!(l, "OK");
    wr.write_all(b"close\n").await.unwrap();
    // close answers OK then cuts the connection
    let mut saw_ok = false;
    for _ in 0..5 {
        match lines.next_line().await.unwrap() {
            None => break,
            Some(l) if l == "OK" => saw_ok = true,
            Some(_) => {}
        }
    }
    assert!(saw_ok, "close doit repondre OK avant de couper");
    assert!(
        lines.next_line().await.unwrap().is_none(),
        "close doit terminer la connexion"
    );
}

/// #110: commands required by Home Assistant / Music Assistant
/// (`seekcur`, `toggleoutput`, `move`, `moveid`).
#[tokio::test]
async fn mpd_seekcur_toggleoutput_move() {
    let (state, _root, src) = spawn_state().await;
    scan(&state, &src).await;

    let (_, ok) = cmd(&state, "add \"src://local1/t1.wav\"").await;
    assert!(ok);
    let (out, ok) = cmd(&state, "addid \"src://local1/t2.wav\"").await;
    assert!(ok);
    let id_t2 = out
        .lines()
        .find_map(|l| l.strip_prefix("Id: "))
        .expect("addid renvoie un Id")
        .to_string();
    wait_queue(&state, 2).await;

    // move 0 1 -> t2 goes to the top (asynchronous: we wait)
    let (_, ok) = cmd(&state, "move 0 1").await;
    assert!(ok);
    let mut out = String::new();
    for _ in 0..100 {
        let (o, ok) = cmd(&state, "playlistinfo").await;
        assert!(ok);
        if o.find("t2.wav").unwrap_or(usize::MAX) < o.find("t1.wav").unwrap_or(usize::MAX) {
            out = o;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        out.find("t2.wav").unwrap_or(usize::MAX) < out.find("t1.wav").unwrap_or(usize::MAX),
        "move 0 1 doit placer t2 en premier: {out}"
    );

    // moveid <id_t2> 1 -> t2 goes back to position 1
    let (_, ok) = cmd(&state, &format!("moveid {id_t2} 1")).await;
    assert!(ok);
    let mut out = String::new();
    for _ in 0..100 {
        let (o, ok) = cmd(&state, "playlistinfo").await;
        assert!(ok);
        if o.find("t1.wav").unwrap_or(usize::MAX) < o.find("t2.wav").unwrap_or(usize::MAX) {
            out = o;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        out.find("t1.wav").unwrap_or(usize::MAX) < out.find("t2.wav").unwrap_or(usize::MAX),
        "moveid doit remettre t1 en premier: {out}"
    );
    let (_, ok) = cmd(&state, "move 0 9").await;
    assert!(!ok, "move hors file doit echouer");
    let (_, ok) = cmd(&state, "moveid nope 0").await;
    assert!(!ok, "moveid inconnu doit echouer");

    // seekcur: absolute, relative +/- (without a DAC in CI the position does not move,
    // we validate the return code)
    let (_, ok) = cmd(&state, "play 0").await;
    assert!(ok);
    for c in ["seekcur 1.0", "seekcur +0.5", "seekcur -0.5"] {
        let (_, ok) = cmd(&state, c).await;
        assert!(ok, "{c} doit reussir");
    }
    let (_, ok) = cmd(&state, "seekcur abc").await;
    assert!(!ok, "seekcur non numerique doit echouer");

    // toggleoutput: switches local <-> browser
    assert!(matches!(
        state.engine.state().output_mode,
        OutputMode::Local
    ));
    let (_, ok) = cmd(&state, "toggleoutput 0").await;
    assert!(ok);
    assert!(
        matches!(state.engine.state().output_mode, OutputMode::Browser),
        "toggleoutput 0 doit passer en navigateur"
    );
    let (out, ok) = cmd(&state, "outputs").await;
    assert!(ok);
    let i0 = out.find("outputid: 0").unwrap();
    let i1 = out.find("outputid: 1").unwrap();
    assert!(out[i0..i1].contains("outputenabled: 0"), "{out}");
    assert!(out[i1..].contains("outputenabled: 1"), "{out}");
    let (_, ok) = cmd(&state, "toggleoutput 9").await;
    assert!(!ok, "outputid inconnu doit echouer");
    let (_, ok) = cmd(&state, "toggleoutput 1").await;
    assert!(ok);
    assert!(matches!(
        state.engine.state().output_mode,
        OutputMode::Local
    ));

    // the new commands are announced in `commands`
    let (out, ok) = cmd(&state, "commands").await;
    assert!(ok);
    for c in ["seekcur", "toggleoutput", "move", "moveid"] {
        assert!(
            out.contains(&format!("command: {c}")),
            "{c} manquant: {out}"
        );
    }
}

async fn start_mpd_server(state: &AppState) -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    let st = state.clone();
    tokio::spawn(async move {
        mpd::serve(st, (std::net::Ipv4Addr::LOCALHOST, port).into())
            .await
            .unwrap()
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    port
}

#[tokio::test]
async fn mpd_token_exige_password_avant_commande() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (state, _root, _src) = spawn_state().await;
    state.settings.write().unwrap().system.access_token = Some("secret-mpd-602".into());
    let port = start_mpd_server(&state).await;

    let sock = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let (rd, mut wr) = sock.into_split();
    let mut lines = BufReader::new(rd).lines();
    assert_eq!(lines.next_line().await.unwrap().unwrap(), "OK MPD 0.24.0");

    // Commands before `password` are rejected with ACK [4@0]
    for c in ["status", "ping", "commands"] {
        wr.write_all(format!("{c}\n").as_bytes()).await.unwrap();
        let reply = lines.next_line().await.unwrap().unwrap();
        assert!(
            reply.starts_with(&format!("ACK [4@0] {{{c}}}")),
            "expected permission ACK for `{c}`, got: {reply}"
        );
    }

    // Wrong password -> ACK [3@0], still unauthenticated
    wr.write_all(b"password mauvais\n").await.unwrap();
    let reply = lines.next_line().await.unwrap().unwrap();
    assert!(
        reply.starts_with("ACK [3@0] {password}"),
        "expected password ACK, got: {reply}"
    );
    wr.write_all(b"status\n").await.unwrap();
    let reply = lines.next_line().await.unwrap().unwrap();
    assert!(
        reply.starts_with("ACK [4@0] {status}"),
        "expected permission ACK after wrong password, got: {reply}"
    );

    // Valid password -> OK, commands succeed
    wr.write_all(b"password secret-mpd-602\n").await.unwrap();
    assert_eq!(lines.next_line().await.unwrap().unwrap(), "OK");

    wr.write_all(b"status\n").await.unwrap();
    let mut buf = String::new();
    loop {
        let l = lines.next_line().await.unwrap().unwrap();
        if l == "OK" {
            break;
        }
        buf.push_str(&l);
        buf.push('\n');
    }
    assert!(buf.contains("state: stop"), "{buf}");

    // `commands` exposes `password`
    wr.write_all(b"commands\n").await.unwrap();
    let mut cmds = String::new();
    loop {
        let l = lines.next_line().await.unwrap().unwrap();
        if l == "OK" {
            break;
        }
        cmds.push_str(&l);
        cmds.push('\n');
    }
    assert!(cmds.contains("command: password"), "{cmds}");

    // Auth is per-connection: a second socket is still unauthenticated, `close` still works
    let sock2 = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let (rd2, mut wr2) = sock2.into_split();
    let mut lines2 = BufReader::new(rd2).lines();
    assert_eq!(lines2.next_line().await.unwrap().unwrap(), "OK MPD 0.24.0");
    wr2.write_all(b"status\n").await.unwrap();
    let reply2 = lines2.next_line().await.unwrap().unwrap();
    assert!(
        reply2.starts_with("ACK [4@0] {status}"),
        "second connection must require password: {reply2}"
    );
    wr2.write_all(b"close\n").await.unwrap();
    assert_eq!(lines2.next_line().await.unwrap().unwrap(), "OK");
    assert!(lines2.next_line().await.unwrap().is_none());
}

#[tokio::test]
async fn mpd_ligne_trop_longue_ferme_connexion() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (state, _root, _src) = spawn_state().await;
    let port = start_mpd_server(&state).await;

    let sock = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let (rd, mut wr) = sock.into_split();
    let mut lines = BufReader::new(rd).lines();
    assert_eq!(lines.next_line().await.unwrap().unwrap(), "OK MPD 0.24.0");

    // Exact 64 KiB line (including newline) works normally
    let prefix = "search title ";
    let ok_line = format!("{prefix}{}\n", "a".repeat(64 * 1024 - prefix.len() - 1));
    assert_eq!(ok_line.len(), 64 * 1024);
    wr.write_all(ok_line.as_bytes()).await.unwrap();
    assert_eq!(lines.next_line().await.unwrap().unwrap(), "OK");

    // Line exceeding 64 KiB without newline closes the connection immediately
    let oversized = vec![b'a'; 64 * 1024 + 1];
    wr.write_all(&oversized).await.unwrap();
    let next = tokio::time::timeout(std::time::Duration::from_secs(2), lines.next_line())
        .await
        .expect("connection should close instead of hanging on oversized line");
    assert!(
        matches!(next, Ok(None) | Err(_)),
        "expected EOF/closed connection on oversized line, got: {next:?}"
    );
}
