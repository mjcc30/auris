//! `http://<name>.ts.net` leads to HTTPS (#940), against a real server and a
//! fake `tailscale` CLI that keeps its `serve` entries in files. The fake is
//! the managed binary of the data dir, so the Tailscale of the machine is
//! never called. Unix only: a script cannot stand for `tailscale.exe`.
#![cfg(unix)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use reqwest::{Client, Method, Response};
use serde_json::Value;

const HOST: &str = "box.example-tailnet.ts.net";
const REDIRECT: &str = "/__tailscale-https";
const TOKEN: &str = "motdepasse-solide-1";

/// `ports/<port>` holds the target of an entry, `calls` the write commands.
/// `status --json` fails while `down` exists; `old` rejects `--http`, as a CLI
/// before 1.52 does.
const FAKE: &str = r#"#!/bin/sh
d=$(dirname "$0")
case "$*" in
  "status --json")
    [ -e "$d/down" ] && exit 1
    echo '{"BackendState":"Running"}'; exit 0 ;;
  "serve status --json")
    tcp=; web=; sep=
    for f in "$d"/ports/*; do
      [ -e "$f" ] || continue
      p=$(basename "$f"); kind=HTTPS; [ "$p" = 80 ] && kind=HTTP
      tcp="$tcp$sep\"$p\":{\"$kind\":true}"
      web="$web$sep\"box.example-tailnet.ts.net:$p\":{\"Handlers\":{\"/\":{\"Proxy\":\"$(cat "$f")\"}}}"
      sep=,
    done
    echo "{\"TCP\":{$tcp},\"Web\":{$web}}"; exit 0 ;;
esac
echo "$*" >> "$d/calls"
case "$*" in
  *--http=*) [ -e "$d/old" ] && { echo "flag provided but not defined: -http" >&2; exit 2; } ;;
esac
port=$(echo "$*" | sed 's/.*--https\{0,1\}=\([0-9]*\).*/\1/')
for last; do :; done
if [ "$last" = off ]; then rm "$d/ports/$port"; else printf %s "$last" > "$d/ports/$port"; fi
"#;

struct Server {
    addr: SocketAddr,
    bin: PathBuf,
}

impl Server {
    async fn start(token: Option<&str>) -> Self {
        let root = std::env::temp_dir().join(format!("auris-ra940-{}", uuid::Uuid::new_v4()));
        let bin = root.join("bin");
        std::fs::create_dir_all(bin.join("ports")).unwrap();
        std::fs::create_dir_all(root.join("music")).unwrap();
        install_fake(&bin);
        let src = auris_core::Source::new_local("local1", root.join("music").to_str().unwrap());
        let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
        let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library, sources, updater, root);
        state.settings.write().unwrap().system.access_token = token.map(str::to_string);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        *state.bound_addr.write().unwrap() = Some(addr);
        let app = router(state).into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { addr, bin }
    }

    /// One request with the headers `tailscale serve` sends (1.107,
    /// `addProxyForwardedHeaders` in `ipn/ipnlocal/serve.go`).
    async fn through_tailscale(&self, proto: &str, path: &str) -> Response {
        self.send(
            Method::GET,
            path,
            &[("host", HOST), ("x-forwarded-proto", proto)],
        )
        .await
    }

    async fn send(&self, method: Method, path: &str, headers: &[(&str, &str)]) -> Response {
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let mut req = http.request(method, format!("http://{}{path}", self.addr));
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        req.header("x-forwarded-for", "100.64.0.9")
            .send()
            .await
            .unwrap()
    }

    /// `POST` publishes, `DELETE` switches remote access off.
    async fn serve(&self, method: Method) -> Value {
        let bearer = format!("Bearer {TOKEN}");
        let path = "/api/remote-access/tailscale/serve";
        let r = self.send(method, path, &[("authorization", &bearer)]).await;
        assert_eq!(r.status(), 200);
        r.json().await.unwrap()
    }

    fn entry(&self, port: u16) -> Option<String> {
        std::fs::read_to_string(self.bin.join(format!("ports/{port}"))).ok()
    }

    fn set_entry(&self, port: u16, target: &str) {
        std::fs::write(self.bin.join(format!("ports/{port}")), target).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        let calls = std::fs::read_to_string(self.bin.join("calls")).unwrap_or_default();
        calls.lines().map(str::to_string).collect()
    }
}

/// Copied by another process: a file this one ever held open for writing can
/// fail to start ("text file busy"), and Auris would try the next candidate.
fn install_fake(bin: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let draft = bin.join("draft");
    std::fs::write(&draft, FAKE).unwrap();
    std::fs::set_permissions(&draft, std::fs::Permissions::from_mode(0o755)).unwrap();
    let copied = std::process::Command::new("cp")
        .arg(&draft)
        .arg(bin.join("tailscale"))
        .status()
        .unwrap();
    assert!(copied.success());
}

/// Auris leaves port 80 to a program of the machine that already uses it.
fn port_80_is_used_here() -> bool {
    let used = std::net::TcpStream::connect("127.0.0.1:80").is_ok();
    if used {
        eprintln!("skipped: a program listens on port 80 of this machine");
    }
    used
}

fn location(r: &Response) -> Option<&str> {
    r.headers().get("location").map(|v| v.to_str().unwrap())
}

/// The reserved path never falls back to the interface.
fn assert_not_found(r: &Response, why: &str) {
    assert_eq!((r.status().as_u16(), location(r)), (404, None), "{why}");
}

#[tokio::test]
async fn publishing_adds_the_redirect_and_switching_off_removes_both() {
    if port_80_is_used_here() {
        return;
    }
    let s = Server::start(Some(TOKEN)).await;
    let port = s.addr.port();
    assert_eq!(s.serve(Method::POST).await["ok"], true);
    assert_eq!(s.entry(443), Some(format!("http://127.0.0.1:{port}")));
    assert_eq!(
        s.entry(80),
        Some(format!("http://127.0.0.1:{port}{REDIRECT}"))
    );

    // no token is asked for the redirect, and nothing but it is answered
    let r = s
        .through_tailscale("http", &format!("{REDIRECT}/share/a%20b?x=1&y=2"))
        .await;
    assert_eq!(r.status(), 307);
    let want = format!("https://{HOST}/share/a%20b?x=1&y=2");
    assert_eq!(location(&r), Some(&*want));
    let api = format!("{REDIRECT}/api/server/stop");
    let r = s.send(Method::POST, &api, &[("host", HOST)]).await;
    assert_eq!(r.status(), 307);

    let off = s.serve(Method::DELETE).await;
    assert_eq!(off["ok"], true, "{off}");
    assert_eq!((s.entry(443), s.entry(80)), (None, None));
    assert_eq!(
        s.calls(),
        [
            format!("serve --bg --https=443 http://127.0.0.1:{port}"),
            format!("serve --bg --http=80 http://127.0.0.1:{port}{REDIRECT}"),
            "serve --http=80 --set-path=/ off".into(),
            "serve --https=443 --set-path=/ off".into(),
        ]
    );
    let r = s.through_tailscale("http", &format!("{REDIRECT}/")).await;
    assert_not_found(&r, "switched off: no address to lead to");
}

#[tokio::test]
async fn other_requests_are_answered_as_before() {
    let s = Server::start(Some(TOKEN)).await;
    s.serve(Method::POST).await;
    // HTTPS through Tailscale: no loop, the token is still asked
    let r = s.through_tailscale("https", "/api/state").await;
    assert_eq!(r.status(), 401);
    let r = s.through_tailscale("https", &format!("{REDIRECT}/")).await;
    assert_not_found(&r, "no loop");
    // LAN address, localhost and another reverse proxy
    let local = s.addr.to_string();
    for host in ["192.0.2.10:3000", "localhost:3000", &local, "music.example"] {
        for path in ["/", "/api/auth/status"] {
            let r = s.send(Method::GET, path, &[("host", host)]).await;
            assert_eq!(location(&r), None, "{host} {path}");
            assert_eq!(r.status(), 200, "{host} {path}");
        }
        for path in ["", "/", "/assets/index.js", "/api/auth/status"] {
            let path = format!("{REDIRECT}{path}");
            let r = s.send(Method::GET, &path, &[("host", host)]).await;
            assert_not_found(&r, &format!("{host} {path}"));
        }
        let r = s.send(Method::GET, "/api/state", &[("host", host)]).await;
        assert_eq!(r.status(), 401, "{host}");
    }
    // Funnel stays refused, on the redirect too
    let funnel = [("host", HOST), ("tailscale-funnel-request", "?1")];
    let r = s.send(Method::GET, &format!("{REDIRECT}/"), &funnel).await;
    assert_eq!(r.status(), 404);
}

#[tokio::test]
async fn an_entry_of_the_owner_is_never_touched() {
    let s = Server::start(None).await;
    let owner = "http://127.0.0.1:9000";
    s.set_entry(80, owner);
    s.set_entry(443, owner);
    assert_eq!(s.serve(Method::POST).await["ok"], true);
    assert_eq!(s.entry(80).as_deref(), Some(owner));
    assert!(s.entry(8443).is_some());
    assert_eq!(s.serve(Method::DELETE).await["ok"], true);
    assert_eq!(s.entry(8443), None);
    assert_eq!(s.entry(80).as_deref(), Some(owner));
    assert_eq!(s.entry(443).as_deref(), Some(owner));
}

#[tokio::test]
async fn the_address_is_kept_while_tailscale_does_not_answer() {
    let s = Server::start(None).await;
    let auris = format!("http://{}", s.addr);
    s.set_entry(443, &auris);
    s.set_entry(80, &format!("{auris}{REDIRECT}"));
    let path = format!("{REDIRECT}/a");
    let want = format!("https://{HOST}/a");
    let r = s.through_tailscale("http", &path).await;
    assert_not_found(&r, "address not known yet");

    let read = async || {
        let r = s.send(Method::GET, "/api/remote-access", &[]).await;
        r.json::<Value>().await.unwrap()["state"].clone()
    };
    assert_eq!(read().await, "ready");
    let r = s.through_tailscale("http", &path).await;
    assert_eq!(location(&r), Some(&*want));
    std::fs::write(s.bin.join("down"), "").unwrap();
    assert_eq!(read().await, "stopped");
    let r = s.through_tailscale("http", &path).await;
    assert_eq!(location(&r), Some(&*want));
    assert!(s.calls().is_empty(), "reading never writes");
}

#[tokio::test]
async fn an_old_cli_still_publishes_over_https() {
    let s = Server::start(None).await;
    std::fs::write(s.bin.join("old"), "").unwrap();
    assert_eq!(s.serve(Method::POST).await["ok"], true);
    assert!(s.entry(443).is_some());
    assert_eq!(s.entry(80), None);
    assert_eq!(s.serve(Method::DELETE).await["ok"], true);
    assert_eq!(s.entry(443), None);
}

#[tokio::test]
async fn switching_off_needs_the_token() {
    let s = Server::start(Some(TOKEN)).await;
    let path = "/api/remote-access/tailscale/serve";
    let r = s.send(Method::DELETE, path, &[]).await;
    assert_eq!(r.status(), 401);
    assert!(s.calls().is_empty());
}
