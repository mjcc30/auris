//! Port 80 of the Tailscale name (#940): `http://<name>.ts.net` leads to the
//! HTTPS address. The `tailscale` CLI has no redirect target, so Auris answers
//! the redirect itself: `tailscale serve --http=80` proxies to
//! [`REDIRECT_PATH`], a path nothing else uses. It tells the requests of port
//! 80 from all the others, and the entry Auris created from the owner's.
//! Pure logic, no I/O.

use serde_json::Value;

use super::{SERVE_HTTPS_PORTS, parse_serve, split_host_port, used_ports};

/// Where the port 80 entry of `tailscale serve` sends its requests.
pub const REDIRECT_PATH: &str = "/__tailscale-https";

const HTTP_PORT: u16 = 80;

/// Who holds port 80 in the `tailscale serve` configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpPort {
    Free,
    /// The redirect entry of this Auris.
    Auris,
    /// An entry Auris did not create: never touched.
    Taken,
}

/// Target of the port 80 entry.
pub fn redirect_target(auris_port: u16) -> String {
    format!("{}{REDIRECT_PATH}", auris_target(auris_port))
}

fn auris_target(auris_port: u16) -> String {
    format!("http://127.0.0.1:{auris_port}")
}

/// Reads who holds port 80 from `tailscale serve status --json`.
pub fn http_port(serve: Option<&str>, auris_port: u16) -> HttpPort {
    let serve = parse_serve(serve);
    if root_proxies_to(&serve, HTTP_PORT, &redirect_target(auris_port)) {
        return HttpPort::Auris;
    }
    // `tailscale serve` without --bg lives in a nested config per session.
    let foreground = serve.get("Foreground").and_then(Value::as_object);
    let taken = std::iter::once(&serve)
        .chain(foreground.into_iter().flat_map(|f| f.values()))
        .any(|config| used_ports(config).contains(&HTTP_PORT));
    if taken {
        HttpPort::Taken
    } else {
        HttpPort::Free
    }
}

/// `--http=80` / `--https=<port>` of every entry that has exactly the form
/// Auris creates, the redirect first. Anything else belongs to the owner.
pub fn auris_serve_flags(serve: Option<&str>, auris_port: u16) -> Vec<String> {
    let config = parse_serve(serve);
    let redirect =
        (http_port(serve, auris_port) == HttpPort::Auris).then(|| format!("--http={HTTP_PORT}"));
    let https = SERVE_HTTPS_PORTS
        .iter()
        .filter(|p| root_proxies_to(&config, **p, &auris_target(auris_port)))
        .map(|p| format!("--https={p}"));
    redirect.into_iter().chain(https).collect()
}

/// The `/` handler published on `port` proxies to exactly `target`.
fn root_proxies_to(serve: &Value, port: u16, target: &str) -> bool {
    let web = serve.get("Web").and_then(Value::as_object);
    web.into_iter().flatten().any(|(key, entry)| {
        split_host_port(key).is_some_and(|(_, p)| p == port)
            && entry["Handlers"]["/"]["Proxy"].as_str() == Some(target)
    })
}

/// Where a request that came through the port 80 entry must go, `None` when it
/// did not come through it. The address is always the `published` one, never
/// built from the request: `host` only has to name this machine, by its full
/// Tailscale name or by the short one MagicDNS also resolves.
pub fn redirect_location(published: &str, host: &str, path_and_query: &str) -> Option<String> {
    let rest = path_and_query.strip_prefix(REDIRECT_PATH)?;
    let slash = match rest.chars().next() {
        Some('/') => "",
        None | Some('?') => "/",
        Some(_) => return None,
    };
    let name = published.strip_prefix("https://")?.split(':').next()?;
    let host = host.split(':').next()?.trim_end_matches('.');
    let known = host.eq_ignore_ascii_case(name)
        || name
            .split('.')
            .next()
            .is_some_and(|short| host.eq_ignore_ascii_case(short));
    known.then(|| format!("{published}{slash}{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORT: u16 = 8080;
    const NAME: &str = "https://box.example-tailnet.ts.net";
    const OURS: &str = "http://127.0.0.1:8080/__tailscale-https";
    const AURIS: &str = "http://127.0.0.1:8080";

    /// Config as printed by `tailscale serve status --json`.
    fn serve(entries: &[(u16, &str, &str)]) -> String {
        let mut config = serde_json::json!({ "TCP": {}, "Web": {} });
        for (port, mount, proxy) in entries {
            let tls = *port != 80;
            config["TCP"][port.to_string()] = if tls {
                serde_json::json!({ "HTTPS": true })
            } else {
                serde_json::json!({ "HTTP": true })
            };
            config["Web"][format!("box.example-tailnet.ts.net:{port}")]["Handlers"][mount] =
                serde_json::json!({ "Proxy": proxy });
        }
        config.to_string()
    }

    #[test]
    fn port_80_is_free_without_any_entry_940() {
        for s in [None, Some(""), Some("{}"), Some("garbage")] {
            assert_eq!(http_port(s, PORT), HttpPort::Free, "{s:?}");
        }
        let https = serve(&[(443, "/", AURIS)]);
        assert_eq!(http_port(Some(&https), PORT), HttpPort::Free);
    }

    #[test]
    fn port_80_of_auris_is_recognised_940() {
        let ours = serve(&[(443, "/", AURIS), (80, "/", OURS)]);
        assert_eq!(http_port(Some(&ours), PORT), HttpPort::Auris);
        // an Auris listening on another port did not create it
        assert_eq!(http_port(Some(&ours), 3000), HttpPort::Taken);
    }

    #[test]
    fn port_80_of_the_owner_is_taken_940() {
        for (mount, proxy) in [
            ("/", "http://127.0.0.1:9000"),
            ("/", AURIS),
            ("/photos", "http://127.0.0.1:9000"),
            ("/photos", OURS),
        ] {
            let s = serve(&[(80, mount, proxy)]);
            assert_eq!(
                http_port(Some(&s), PORT),
                HttpPort::Taken,
                "{mount} {proxy}"
            );
        }
        let tcp = r#"{"TCP":{"80":{"TCPForward":"127.0.0.1:9000"}}}"#;
        assert_eq!(http_port(Some(tcp), PORT), HttpPort::Taken);
        let foreground = r#"{"Foreground":{"session":{"TCP":{"80":{"HTTP":true}}}}}"#;
        assert_eq!(http_port(Some(foreground), PORT), HttpPort::Taken);
        let other_port = r#"{"Foreground":{"session":{"TCP":{"81":{"HTTP":true}}}}}"#;
        assert_eq!(http_port(Some(other_port), PORT), HttpPort::Free);
    }

    #[test]
    fn only_the_entries_of_auris_are_removed_940() {
        let both = serve(&[(443, "/", AURIS), (80, "/", OURS)]);
        assert_eq!(
            auris_serve_flags(Some(&both), PORT),
            ["--http=80", "--https=443"]
        );
        let high = serve(&[
            (443, "/", "http://127.0.0.1:9000"),
            (8443, "/", AURIS),
            (80, "/", "http://127.0.0.1:9000"),
        ]);
        assert_eq!(auris_serve_flags(Some(&high), PORT), ["--https=8443"]);
        // another mount point or another form is the owner's work
        let owner = serve(&[
            (443, "/music", AURIS),
            (8443, "/", "http://localhost:8080"),
            (80, "/", AURIS),
        ]);
        assert!(auris_serve_flags(Some(&owner), PORT).is_empty());
        assert!(auris_serve_flags(None, PORT).is_empty());
    }

    #[test]
    fn the_location_keeps_path_and_query_940() {
        for (rest, want) in [
            ("", "/"),
            ("/", "/"),
            ("?x=1", "/?x=1"),
            (
                "/share/a%20b?t=1&u=%2F..%2F&r=?",
                "/share/a%20b?t=1&u=%2F..%2F&r=?",
            ),
            ("//evil.example/", "//evil.example/"),
        ] {
            let path = format!("{REDIRECT_PATH}{rest}");
            assert_eq!(
                redirect_location(NAME, "box.example-tailnet.ts.net", &path),
                Some(format!("{NAME}{want}")),
                "{rest}"
            );
        }
        let high = format!("{NAME}:8443");
        assert_eq!(
            redirect_location(&high, "box.example-tailnet.ts.net", "/__tailscale-https/a"),
            Some(format!("{NAME}:8443/a"))
        );
    }

    #[test]
    fn the_location_never_leaves_the_published_name_940() {
        // the text after the prefix must not extend the host name
        for path in [
            "/__tailscale-https@evil.example/",
            "/__tailscale-https.evil.example/",
            "/__tailscale-https:8080/",
            "/",
            "/api/state",
            "/x/__tailscale-https/",
        ] {
            assert_eq!(
                redirect_location(NAME, "box.example-tailnet.ts.net", path),
                None,
                "{path}"
            );
        }
    }

    #[test]
    fn only_the_names_of_this_machine_are_redirected_940() {
        let to = |host: &str| redirect_location(NAME, host, "/__tailscale-https/");
        for host in [
            "box.example-tailnet.ts.net",
            "BOX.Example-Tailnet.ts.net.",
            "box.example-tailnet.ts.net:80",
            "box",
            "Box:80",
        ] {
            assert_eq!(to(host), Some(format!("{NAME}/")), "{host}");
        }
        for host in [
            "",
            "127.0.0.1:8080",
            "localhost",
            "[::1]:8080",
            "192.0.2.10",
            "evil.example",
            "box.evil.example",
            "example-tailnet.ts.net",
        ] {
            assert_eq!(to(host), None, "{host}");
        }
        assert_eq!(
            redirect_location("http://box.x.ts.net", "box", "/__tailscale-https/"),
            None
        );
    }
}
