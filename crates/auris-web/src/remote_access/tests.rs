use super::*;

const RUNNING: &str = r#"{"BackendState":"Running"}"#;

fn cands(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn managed_binary_is_the_first_candidate() {
    let dir = std::env::temp_dir().join("auris-ra-candidates-874");
    let c = candidates(&dir);
    assert_eq!(
        c[0],
        auris_sources::tailscale::managed_path(&dir)
            .display()
            .to_string()
    );
    assert_eq!(c[1], "tailscale");
}

#[tokio::test]
async fn no_binary_anywhere_means_none() {
    let (status, serve) = probe_with(|_, _| async { Run::NotFound }, &cands(&["a"]), &[]).await;
    assert_eq!((status, serve), (None, None));
}

#[tokio::test]
async fn falls_back_to_the_next_candidate() {
    let (status, serve) = probe_with(
        |bin, args| async move {
            if bin != "b" {
                return Run::NotFound;
            }
            Run::Out(if args[0] == "status" { RUNNING } else { "{}" }.into())
        },
        &cands(&["a", "b"]),
        &[],
    )
    .await;
    assert_eq!(status.as_deref(), Some(RUNNING));
    assert_eq!(serve.as_deref(), Some("{}"));
}

#[tokio::test]
async fn silent_binary_is_installed_but_down() {
    let (status, serve) = probe_with(|_, _| async { Run::Silent }, &cands(&["a"]), &[]).await;
    assert_eq!((status.as_deref(), serve), (Some(""), None));
}

#[tokio::test]
async fn serve_is_not_asked_when_not_connected() {
    let (status, serve) = probe_with(
        |_, args| async move {
            assert_eq!(args, ["status", "--json"], "read-only, status only");
            Run::Out(r#"{"BackendState":"Stopped"}"#.into())
        },
        &cands(&["a"]),
        &[],
    )
    .await;
    assert!(status.is_some());
    assert_eq!(serve, None);
}

#[tokio::test]
async fn only_read_commands_are_ever_run() {
    let seen = std::sync::Mutex::new(Vec::new());
    let seen_ref = &seen;
    probe_with(
        |_, args| async move {
            seen_ref.lock().unwrap().push(args.join(" "));
            Run::Out(RUNNING.into())
        },
        &cands(&["a"]),
        &[],
    )
    .await;
    assert_eq!(
        *seen.lock().unwrap(),
        ["status --json", "serve status --json"]
    );
}

#[test]
fn serve_args_match_the_documented_command() {
    assert_eq!(
        serve_args(8443, 3000),
        ["serve", "--bg", "--https=8443", "http://127.0.0.1:3000"]
    );
}

#[tokio::test]
async fn action_falls_through_missing_binaries_and_extracts_the_login_url() {
    let r = action_with(
        |bin, _args, _timeout| async move {
            if bin == "missing" {
                None
            } else {
                Some(ActionRun {
                    output: "To authenticate, visit:\n\n\thttps://login.tailscale.com/a/abc123\n"
                        .into(),
                    success: false,
                })
            }
        },
        &cands(&["missing", "tailscale"]),
        vec!["up".into()],
        UP_TIMEOUT,
    )
    .await;
    assert!(!r.ok);
    assert_eq!(
        r.login_url.as_deref(),
        Some("https://login.tailscale.com/a/abc123")
    );
    assert!(r.error.is_none());
}

#[tokio::test]
async fn action_without_any_binary_reports_an_error() {
    let r = action_with(
        |_, _, _| async { None },
        &cands(&["missing"]),
        vec!["up".into()],
        UP_TIMEOUT,
    )
    .await;
    assert!(!r.ok);
    assert!(r.login_url.is_none());
    assert!(r.error.is_some());
}

#[tokio::test]
async fn action_keeps_the_output_printed_before_the_timeout() {
    // A command that prints the login URL then blocks: the URL must
    // survive the timeout kill (headless `tailscale up` flow, #874).
    #[cfg(windows)]
    let (bin, args): (String, Vec<String>) = (
        "cmd".into(),
        vec![
            "/c".into(),
            "echo https://login.tailscale.com/a/abc123&& ping -n 6 127.0.0.1 >nul".into(),
        ],
    );
    #[cfg(unix)]
    let (bin, args): (String, Vec<String>) = (
        "sh".into(),
        vec![
            "-c".into(),
            "echo https://login.tailscale.com/a/abc123; sleep 5".into(),
        ],
    );
    let r = run_action(bin, args, Duration::from_secs(2)).await.unwrap();
    assert!(!r.success, "killed on timeout");
    assert!(
        r.output.contains("https://login.tailscale.com/a/abc123"),
        "{}",
        r.output
    );
}

#[tokio::test]
async fn action_reports_success_and_combined_output() {
    #[cfg(windows)]
    let (bin, args): (String, Vec<String>) = (
        "cmd".into(),
        vec!["/c".into(), "echo hello&& echo err 1>&2".into()],
    );
    #[cfg(unix)]
    let (bin, args): (String, Vec<String>) = (
        "sh".into(),
        vec!["-c".into(), "echo hello; echo err 1>&2".into()],
    );
    let r = run_action(bin, args, Duration::from_secs(10))
        .await
        .unwrap();
    assert!(r.success);
    assert!(r.output.contains("hello"), "{}", r.output);
    assert!(r.output.contains("err"), "{}", r.output);
}

#[tokio::test]
async fn action_is_none_when_the_binary_does_not_exist() {
    let r = run_action(
        "definitely-not-a-binary-xyz-874".into(),
        vec![],
        Duration::from_secs(1),
    )
    .await;
    assert!(r.is_none());
}

#[test]
fn with_socket_prepends_the_global_flag_893() {
    assert_eq!(
        with_socket(
            vec!["up".into()],
            &["--socket=/data/tailscale/tailscaled.sock".into()]
        ),
        vec!["--socket=/data/tailscale/tailscaled.sock", "up"]
    );
    assert_eq!(with_socket(vec!["up".into()], &[]), vec!["up"]);
}

#[test]
fn daemon_error_matches_the_ui_pattern_886() {
    let r = daemon_error(&auris_core::AurisError::other("no tailscaled binary"));
    assert!(!r.ok);
    assert_eq!(r.error.as_deref(), Some("autre: no tailscaled binary"));
    assert!(r.login_url.is_none());
    assert!(r.output.is_empty());
}

#[tokio::test]
async fn probe_passes_the_managed_socket_to_every_call_886() {
    let sock = vec!["--socket=/data/tailscale/tailscaled.sock".to_string()];
    let seen = std::sync::Mutex::new(Vec::new());
    let seen_ref = &seen;
    probe_with(
        |_, args| async move {
            seen_ref.lock().unwrap().push(args.join(" "));
            Run::Out(RUNNING.into())
        },
        &cands(&["a"]),
        &sock,
    )
    .await;
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            "--socket=/data/tailscale/tailscaled.sock status --json",
            "--socket=/data/tailscale/tailscaled.sock serve status --json",
        ]
    );
}

/// Port chosen when the programs of the machine listen on `local`.
async fn chosen(serve: Option<&str>, local: &[u16]) -> Option<u16> {
    choose_https_port(serve, 3000, |p| std::future::ready(local.contains(&p))).await
}

#[tokio::test]
async fn a_local_program_keeps_its_port_963() {
    assert_eq!(chosen(None, &[]).await, Some(443));
    assert_eq!(chosen(None, &[443]).await, Some(8443));
    assert_eq!(chosen(None, &[443, 8443]).await, Some(10000));
    assert_eq!(chosen(None, &[8443, 10000]).await, Some(443));
    assert_eq!(chosen(None, &[443, 8443, 10000]).await, None);
    // a serve entry of the owner on 443, a program on 8443
    let owner = r#"{"TCP":{"443":{"HTTPS":true}}}"#;
    assert_eq!(chosen(Some(owner), &[8443]).await, Some(10000));
    assert_eq!(chosen(Some(owner), &[8443, 10000]).await, None);
}

#[tokio::test]
async fn a_published_auris_is_not_moved_963() {
    for port in [443, 8443] {
        let serve = format!(
            r#"{{"TCP":{{"{port}":{{"HTTPS":true}}}},"Web":{{"box.example-tailnet.ts.net:{port}":{{"Handlers":{{"/":{{"Proxy":"http://127.0.0.1:3000"}}}}}}}}}}"#
        );
        // its own entry may be what answers: the ports are not even tried
        let got = choose_https_port(Some(&serve), 3000, |p| async move {
            panic!("port {p} was tried")
        })
        .await;
        assert_eq!(got, Some(port));
    }
}

/// Commands `publish` runs for the chosen port, with its result.
async fn published(https_port: Option<u16>) -> (Vec<String>, TailscaleCommandResult) {
    let seen = std::sync::Mutex::new(Vec::new());
    let r = publish(
        |_, args, _| {
            seen.lock().unwrap().push(args.join(" "));
            std::future::ready(Some(ActionRun {
                output: String::new(),
                success: true,
            }))
        },
        &cands(&["ts"]),
        &["--socket=/d/s".into()],
        https_port,
        3000,
    )
    .await;
    (seen.into_inner().unwrap(), r)
}

#[tokio::test]
async fn nothing_is_published_without_a_free_port_963() {
    let (commands, r) = published(None).await;
    assert!(commands.is_empty(), "{commands:?}");
    assert!(!r.ok);
    assert_eq!(r.error.as_deref(), Some(NO_FREE_HTTPS_PORT));

    let (commands, r) = published(Some(8443)).await;
    assert_eq!(
        commands,
        ["--socket=/d/s serve --bg --https=8443 http://127.0.0.1:3000"]
    );
    assert!(r.ok && r.error.is_none());
}
