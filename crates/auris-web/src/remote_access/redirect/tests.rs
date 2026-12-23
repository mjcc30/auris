//! The commands are never run here: `apply` and `unpublish` get a fake runner.

use super::*;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

const NAME: &str = "https://box.example-tailnet.ts.net";
const HOST: &str = "box.example-tailnet.ts.net";

/// Runs `location` with the headers of `tailscale serve` on its HTTP port.
fn to(peer: &str, host: Option<&str>, proto: Option<&str>) -> Option<String> {
    let mut headers = HeaderMap::new();
    for (name, value) in [("host", host), ("x-forwarded-proto", proto)] {
        if let Some(v) = value {
            headers.insert(name, v.parse().unwrap());
        }
    }
    let path = format!("{REDIRECT_PATH}/share/a?b=c");
    location(NAME, peer.parse().ok(), &headers, &path)
}

#[test]
fn plain_http_from_tailscale_is_redirected_940() {
    let want = Some(format!("{NAME}/share/a?b=c"));
    for peer in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
        assert_eq!(to(peer, Some(HOST), Some("http")), want, "{peer}");
        // tailscale 1.80 sends no X-Forwarded-Proto on its HTTP port
        assert_eq!(to(peer, Some(HOST), None), want, "{peer}");
    }
}

#[test]
fn everything_else_is_not_redirected_940() {
    // no loop: the HTTPS port says so
    assert_eq!(to("127.0.0.1", Some(HOST), Some("https")), None);
    assert_eq!(to("127.0.0.1", Some(HOST), Some("HTTPS")), None);
    // a device of the LAN forging the Host header
    assert_eq!(to("192.0.2.10", Some(HOST), Some("http")), None);
    assert_eq!(to("unknown peer", Some(HOST), Some("http")), None);
    // localhost, another reverse proxy
    assert_eq!(to("127.0.0.1", Some("127.0.0.1:3000"), None), None);
    assert_eq!(to("127.0.0.1", Some("music.example"), Some("http")), None);
    assert_eq!(to("127.0.0.1", None, None), None);
}

#[test]
fn the_port_80_entry_follows_the_publication_940() {
    use HttpPort::{Auris, Free, Taken};
    assert_eq!(next_step(true, Free, false), Step::Add);
    assert_eq!(next_step(true, Auris, false), Step::Nothing);
    assert_eq!(next_step(true, Auris, true), Step::Nothing);
    assert_eq!(next_step(false, Auris, false), Step::Remove);
    for (port80, host_uses_80) in [(Free, false), (Free, true), (Taken, false)] {
        assert_eq!(next_step(false, port80, host_uses_80), Step::Nothing);
    }
    for (port80, host_uses_80) in [(Free, true), (Taken, false), (Taken, true)] {
        assert!(matches!(
            next_step(true, port80, host_uses_80),
            Step::LeaveAlone(_)
        ));
    }
}

#[tokio::test]
async fn a_program_listening_on_the_port_is_seen_940() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    assert!(answers_locally(port).await);
    // a port just freed could be taken again by another test
    let start = std::time::Instant::now();
    assert!(!answers_locally(1).await);
    // Windows takes 2 s to refuse a connection: the wait is bounded (#963)
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn only_a_missing_tailscale_ends_the_start_up_sync_940() {
    assert!(nothing_to_wait_for(RemoteState::NotInstalled));
    // connected, but `serve status` gave no answer: ask again too
    for state in [
        RemoteState::Stopped,
        RemoteState::NotPublished,
        RemoteState::Ready,
    ] {
        assert!(!nothing_to_wait_for(state), "{state:?}");
    }
}

/// Commands `step` runs, with a managed socket.
async fn commands_of(step: Step) -> Vec<String> {
    let seen = Mutex::new(Vec::new());
    apply(
        |bin, args, _| {
            seen.lock()
                .unwrap()
                .push(format!("{bin} {}", args.join(" ")));
            async { None }
        },
        &["ts".into()],
        &["--socket=/d/s".into()],
        step,
        3000,
    )
    .await;
    seen.into_inner().unwrap()
}

#[tokio::test]
async fn each_step_runs_its_exact_command_940() {
    assert_eq!(
        commands_of(Step::Add).await,
        ["ts --socket=/d/s serve --bg --http=80 http://127.0.0.1:3000/__tailscale-https"]
    );
    assert_eq!(
        commands_of(Step::Remove).await,
        ["ts --socket=/d/s serve --http=80 --set-path=/ off"]
    );
    assert!(commands_of(Step::Nothing).await.is_empty());
    assert!(commands_of(Step::LeaveAlone("x")).await.is_empty());
}

#[tokio::test]
async fn unpublish_tries_every_entry_and_reports_a_failure_940() {
    let seen = Mutex::new(Vec::new());
    let r = unpublish(
        |_, args, _| {
            let line = args.join(" ");
            let success = !line.contains("--http=80");
            seen.lock().unwrap().push(line);
            async move {
                Some(ActionRun {
                    output: if success { "removed" } else { "denied" }.into(),
                    success,
                })
            }
        },
        &["ts".into()],
        &[],
        vec!["--http=80".into(), "--https=8443".into()],
    )
    .await;
    assert_eq!(
        seen.into_inner().unwrap(),
        [
            "serve --http=80 --set-path=/ off",
            "serve --https=8443 --set-path=/ off"
        ]
    );
    assert!(!r.ok);
    assert_eq!(r.output, "denied\nremoved");
    assert_eq!(r.error, None);
}

#[tokio::test]
async fn unpublish_without_entry_or_without_cli_940() {
    let none = unpublish(|_, _, _| async { None }, &["ts".into()], &[], vec![]).await;
    assert!(none.ok && none.error.is_none());
    let flags = vec!["--https=443".into()];
    let no_cli = unpublish(|_, _, _| async { None }, &["ts".into()], &[], flags).await;
    assert!(!no_cli.ok && no_cli.error.is_some());
}

#[tokio::test]
async fn the_start_up_sync_never_gives_up_on_tailscale_940() {
    let ms = Duration::from_millis;
    // waits 1, 2, then 4 ms each time: the cap bounds the wait, not the tries
    for (succeeds_at, waited) in [(1, 0), (3, 3), (12, 39)] {
        let n = AtomicU32::new(0);
        let start = std::time::Instant::now();
        let attempt = || {
            let done = n.fetch_add(1, Ordering::Relaxed) + 1 >= succeeds_at;
            async move { done }
        };
        retry(attempt, ms(1), ms(4)).await;
        assert_eq!(n.load(Ordering::Relaxed), succeeds_at);
        assert!(start.elapsed() >= ms(waited), "{:?}", start.elapsed());
        // without the cap, 12 attempts would wait 2047 ms
        assert!(start.elapsed() < ms(1500), "{:?}", start.elapsed());
    }
}
