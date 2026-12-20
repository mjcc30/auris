use super::*;

const SEC: RemoteSecurity = RemoteSecurity {
    token_configured: false,
    behind_tls_proxy: false,
};

/// Trimmed `tailscale status --json` of a connected machine.
const RUNNING: &str = r#"{"Version":"1.80.0","BackendState":"Running","Self":{"DNSName":"box.example-tailnet.ts.net.","Online":true}}"#;
const NEEDS_LOGIN: &str = r#"{"BackendState":"NeedsLogin","Self":null}"#;
const STOPPED: &str = r#"{"BackendState":"Stopped"}"#;

fn serve_json(entries: &[(&str, &str)]) -> String {
    let tcp: Vec<String> = entries
        .iter()
        .map(|(k, _)| format!(r#""{}":{{"HTTPS":true}}"#, k.rsplit(':').next().unwrap()))
        .collect();
    let web: Vec<String> = entries
        .iter()
        .map(|(k, proxy)| format!(r#""{k}":{{"Handlers":{{"/":{{"Proxy":"{proxy}"}}}}}}"#))
        .collect();
    format!(
        r#"{{"TCP":{{{}}},"Web":{{{}}}}}"#,
        tcp.join(","),
        web.join(",")
    )
}

fn ids(a: &RemoteAccess) -> Vec<(&str, bool)> {
    a.commands.iter().map(|c| (&*c.id, c.done)).collect()
}

#[test]
fn binary_absent_is_not_installed() {
    let a = analyze(None, None, 8080, SEC);
    assert_eq!(a.state, RemoteState::NotInstalled);
    assert_eq!(a.url, None);
    assert_eq!(
        ids(&a),
        [("install", false), ("up", false), ("serve", false)]
    );
    assert_eq!(a.commands[0].command, "https://tailscale.com/download");
    assert_eq!(a.commands[1].command, "tailscale up");
    assert_eq!(
        a.commands[2].command,
        "tailscale serve --bg --https=443 http://127.0.0.1:8080"
    );
}

#[test]
fn daemon_down_or_logged_out_is_stopped() {
    for out in ["", "garbage", STOPPED, NEEDS_LOGIN, "{}"] {
        let a = analyze(Some(out), None, 8080, SEC);
        assert_eq!(a.state, RemoteState::Stopped, "{out:?}");
        assert_eq!(
            ids(&a),
            [("install", true), ("up", false), ("serve", false)]
        );
    }
}

#[test]
fn connected_without_serve_is_not_published() {
    for serve in [None, Some(""), Some("{}"), Some("not json")] {
        let a = analyze(Some(RUNNING), serve, 8080, SEC);
        assert_eq!(a.state, RemoteState::NotPublished, "{serve:?}");
        assert_eq!(a.url, None);
        assert_eq!(a.https_port, 443);
        assert_eq!(ids(&a), [("install", true), ("up", true), ("serve", false)]);
    }
}

#[test]
fn port_443_taken_by_another_service_proposes_8443() {
    let serve = serve_json(&[("box.example-tailnet.ts.net:443", "http://127.0.0.1:3000")]);
    let a = analyze(Some(RUNNING), Some(&serve), 8080, SEC);
    assert_eq!(a.state, RemoteState::NotPublished);
    assert_eq!(a.https_port, 8443);
    assert_eq!(
        a.commands[2].command,
        "tailscale serve --bg --https=8443 http://127.0.0.1:8080"
    );
}

#[test]
fn ports_443_and_8443_taken_proposes_10000() {
    let serve = serve_json(&[
        ("box.example-tailnet.ts.net:443", "http://127.0.0.1:3000"),
        ("box.example-tailnet.ts.net:8443", "http://127.0.0.1:3001"),
    ]);
    let a = analyze(Some(RUNNING), Some(&serve), 8080, SEC);
    assert_eq!(a.state, RemoteState::NotPublished);
    assert_eq!(a.https_port, 10000);
}

#[test]
fn handler_pointing_to_auris_is_ready_on_443() {
    let serve = serve_json(&[("box.example-tailnet.ts.net:443", "http://127.0.0.1:8080")]);
    let a = analyze(Some(RUNNING), Some(&serve), 8080, SEC);
    assert_eq!(a.state, RemoteState::Ready);
    assert_eq!(a.url.as_deref(), Some("https://box.example-tailnet.ts.net"));
    assert_eq!(a.https_port, 443);
    assert_eq!(ids(&a), [("install", true), ("up", true), ("serve", true)]);
}

#[test]
fn ready_on_8443_keeps_the_port_in_the_url() {
    let serve = serve_json(&[
        ("box.example-tailnet.ts.net:443", "http://127.0.0.1:3000"),
        ("box.example-tailnet.ts.net:8443", "http://localhost:8080"),
    ]);
    let a = analyze(Some(RUNNING), Some(&serve), 8080, SEC);
    assert_eq!(a.state, RemoteState::Ready);
    assert_eq!(
        a.url.as_deref(),
        Some("https://box.example-tailnet.ts.net:8443")
    );
    assert_eq!(a.https_port, 8443);
    assert_eq!(
        a.commands[2].command,
        "tailscale serve --bg --https=8443 http://127.0.0.1:8080"
    );
}

#[test]
fn proxy_spellings_pointing_to_auris() {
    for p in [
        "http://127.0.0.1:8080",
        "http://127.0.0.1:8080/",
        "http://localhost:8080",
        "http://[::1]:8080",
        "127.0.0.1:8080",
        "8080",
    ] {
        assert!(proxies_to_loopback(p, 8080), "{p}");
    }
    for p in [
        "http://127.0.0.1:8081",
        "http://192.168.1.5:8080",
        "http://example.org:8080",
        "localhost",
        "",
    ] {
        assert!(!proxies_to_loopback(p, 8080), "{p}");
    }
}

#[test]
fn handler_on_another_port_is_not_ready() {
    let serve = serve_json(&[("box.example-tailnet.ts.net:443", "http://127.0.0.1:8081")]);
    let a = analyze(Some(RUNNING), Some(&serve), 8080, SEC);
    assert_eq!(a.state, RemoteState::NotPublished);
}

#[test]
fn plain_http_listener_is_not_ready() {
    let serve = r#"{"TCP":{"80":{"HTTP":true}},"Web":{"box.example-tailnet.ts.net:80":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:8080"}}}}}"#;
    let a = analyze(Some(RUNNING), Some(serve), 8080, SEC);
    assert_eq!(a.state, RemoteState::NotPublished);
}

#[test]
fn security_is_passed_through_and_json_shape_is_stable() {
    let sec = RemoteSecurity {
        token_configured: true,
        behind_tls_proxy: true,
    };
    let a = analyze(None, None, 8080, sec);
    let v = serde_json::to_value(&a).unwrap();
    assert_eq!(v["state"], "not_installed");
    assert!(v.get("url").is_none());
    assert_eq!(v["https_port"], 443);
    assert_eq!(v["auris_port"], 8080);
    assert_eq!(v["security"]["token_configured"], true);
    assert_eq!(v["security"]["behind_tls_proxy"], true);
    assert_eq!(v["commands"][2]["id"], "serve");
}
