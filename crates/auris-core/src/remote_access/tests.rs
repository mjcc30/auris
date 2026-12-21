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

// #874 — managed Tailscale install: pure helpers and shared models.

#[test]
fn tarball_arch_maps_linux_rust_targets_874() {
    assert_eq!(tarball_arch("linux", "x86_64"), Some("amd64"));
    assert_eq!(tarball_arch("linux", "aarch64"), Some("arm64"));
    assert_eq!(tarball_arch("linux", "arm"), Some("arm"));
    assert_eq!(tarball_arch("linux", "x86"), Some("x86"));
    assert_eq!(tarball_arch("linux", "powerpc64"), Some("ppc64le"));
    assert_eq!(tarball_arch("linux", "s390x"), Some("s390x"));
    assert_eq!(tarball_arch("linux", "riscv64"), Some("riscv64"));
    // No static tarball for these: the caller must fall back to manual install.
    assert_eq!(tarball_arch("windows", "x86_64"), None);
    assert_eq!(tarball_arch("macos", "aarch64"), None);
    assert_eq!(tarball_arch("linux", "mips"), None);
}

#[test]
fn tarball_name_formats_the_stable_file_874() {
    assert_eq!(
        tarball_name("1.106.7", "amd64"),
        "tailscale_1.106.7_amd64.tgz"
    );
    assert_eq!(
        tarball_name("1.106.7", "arm64"),
        "tailscale_1.106.7_arm64.tgz"
    );
}

#[test]
fn latest_version_reads_the_stable_listing_874() {
    let html = r#"<html><body>
      <select name="v"><option value="latest" selected>latest</option>
      <option value="1.106.7">1.106.7</option></select>
      <ul><li><a href="tailscale_1.106.7_amd64.tgz">tailscale_1.106.7_amd64.tgz</a></li>
      <li><a href="tailscale_1.106.7_arm64.tgz">tailscale_1.106.7_arm64.tgz</a></li></ul>
      </body></html>"#;
    assert_eq!(
        latest_version_from_listing(html).as_deref(),
        Some("1.106.7")
    );
    assert_eq!(latest_version_from_listing("no tarballs here"), None);
    assert_eq!(latest_version_from_listing(""), None);
    // A malformed version prefix is skipped, not returned.
    assert_eq!(
        latest_version_from_listing("tailscale_1.106_amd64.tgz tailscale_2.0.1_arm64.tgz"),
        Some("2.0.1".to_string())
    );
}

#[test]
fn sha256_text_accepts_bare_hex_and_coreutils_lines_874() {
    let hex = "a".repeat(64);
    assert_eq!(sha256_from_text(&hex), Some(hex.clone()));
    assert_eq!(
        sha256_from_text(&format!("{hex}  tailscale_1.106.7_amd64.tgz\n")),
        Some(hex.clone())
    );
    assert_eq!(
        sha256_from_text(&format!("{hex} *tailscale.tgz")),
        Some(hex)
    );
    assert_eq!(sha256_from_text("xyz"), None);
    assert_eq!(sha256_from_text(""), None);
    assert_eq!(sha256_from_text(&"a".repeat(63)), None);
}

#[test]
fn login_url_extracted_from_up_output_874() {
    let out = "To authenticate, visit:\n\n\thttps://login.tailscale.com/a/abc123def456\n";
    assert_eq!(
        login_url_from_output(out).as_deref(),
        Some("https://login.tailscale.com/a/abc123def456")
    );
    // Quoted or punctuated mentions still resolve to the bare URL.
    assert_eq!(
        login_url_from_output("open \"https://login.tailscale.com/a/xyz\". now").as_deref(),
        Some("https://login.tailscale.com/a/xyz")
    );
    assert_eq!(
        login_url_from_output("tailscale up: already logged in"),
        None
    );
    assert_eq!(login_url_from_output("https://example.com/a/abc"), None);
    assert_eq!(login_url_from_output(""), None);
}

#[test]
fn binary_member_name_matches_tar_entries_874() {
    assert_eq!(
        binary_member_name("tailscale_1.106.7_amd64/tailscale"),
        Some("tailscale")
    );
    assert_eq!(
        binary_member_name("tailscale_1.106.7_amd64/tailscaled"),
        Some("tailscaled")
    );
    assert_eq!(binary_member_name("tailscale"), Some("tailscale"));
    assert_eq!(
        binary_member_name("tailscale_1.106.7_amd64/systemd/tailscaled.service"),
        None
    );
    assert_eq!(binary_member_name("tailscale_1.106.7_amd64/"), None);
}

#[test]
fn command_result_omits_absent_optional_fields_874() {
    let r = TailscaleCommandResult {
        ok: false,
        output: "boom".into(),
        login_url: None,
        error: Some("no binary".into()),
    };
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["output"], "boom");
    assert!(v.get("login_url").is_none());
    assert_eq!(v["error"], "no binary");
    let r = TailscaleCommandResult {
        ok: false,
        output: String::new(),
        login_url: Some("https://login.tailscale.com/a/abc".into()),
        error: None,
    };
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["login_url"], "https://login.tailscale.com/a/abc");
    assert!(v.get("error").is_none());
}

#[test]
fn free_https_port_skips_taken_ports_874() {
    assert_eq!(free_https_port(None), 443);
    assert_eq!(free_https_port(Some("not json")), 443);
    assert_eq!(free_https_port(Some("{}")), 443);
    let serve = serve_json(&[("box.example-tailnet.ts.net:443", "http://127.0.0.1:3000")]);
    assert_eq!(free_https_port(Some(&serve)), 8443);
    let serve = serve_json(&[
        ("box.example-tailnet.ts.net:443", "http://127.0.0.1:3000"),
        ("box.example-tailnet.ts.net:8443", "http://127.0.0.1:3001"),
    ]);
    assert_eq!(free_https_port(Some(&serve)), 10000);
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
