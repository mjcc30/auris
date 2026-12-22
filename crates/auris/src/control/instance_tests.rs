//! Tests of the server lookup (#896).

use std::io::{Read, Write};

use super::super::systemd::Scope;
use super::*;

/// Data directory removed at the end of the test.
struct Dir(
    PathBuf,
    #[expect(dead_code, reason = "held")] std::sync::RwLockReadGuard<'static, ()>,
);

impl Dir {
    fn new(tag: &str, config: &str) -> Self {
        let name = format!("auris-instance-896-{tag}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("config.toml"), config).unwrap();
        let env = crate::config::TEST_ENV
            .read()
            .unwrap_or_else(|e| e.into_inner());
        Dir(path, env)
    }

    fn args(&self) -> InstanceArgs {
        InstanceArgs {
            data_dir: Some(self.0.clone()),
            ..Default::default()
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn addr(text: &str) -> SocketAddr {
    text.parse().unwrap()
}

fn unit(scope: Scope, active: bool, port: u16) -> Unit {
    Unit {
        scope,
        active,
        state: if active { "active" } else { "inactive" }.into(),
        port: Some(port),
        data_dir: None,
    }
}

/// Server on 127.0.0.1 whose reply depends on the request head.
fn server(reply: impl Fn(&str) -> String + Send + 'static) -> SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let reply = reply(&String::from_utf8_lossy(&buf[..n]));
            let _ = stream.write_all(format!("HTTP/1.0 {reply}").as_bytes());
        }
    });
    addr
}

fn at(addr: SocketAddr, token: Option<&str>) -> Instance {
    Instance {
        addrs: vec![addr],
        token: token.map(str::to_string),
        unit: None,
        dir: PathBuf::new(),
    }
}

#[test]
fn port_and_token_come_from_config_toml_896() {
    let dir = Dir::new(
        "config",
        "port = 4010\nhost = \"0.0.0.0\"\n[settings.system]\naccess_token = \"from-file\"\n",
    );
    let service = Unit {
        port: None,
        data_dir: Some(dir.0.clone()),
        ..unit(Scope::User, true, 0)
    };
    let found = Instance::resolve(&InstanceArgs::default(), vec![service]);
    assert_eq!(found.addrs, [addr("127.0.0.1:4010")]);
    assert_eq!(found.token.as_deref(), Some("from-file"));

    let found = Instance::by_hand(&dir.args());
    assert_eq!(found.token.as_deref(), Some("from-file"));
    assert_eq!(found.log_file(), dir.0.join("logs/auris.log"));

    let found = Instance::by_hand(&InstanceArgs {
        port: Some(4011),
        token: Some("given".into()),
        ..dir.args()
    });
    assert_eq!(found.addrs, [addr("127.0.0.1:4011")]);
    assert_eq!(found.token.as_deref(), Some("given"));
}

#[test]
fn a_port_edited_in_config_toml_does_not_hide_the_server_896() {
    let dir = Dir::new("edited", "port = 4021\n");
    let recorded = Listening::record(&dir.0, addr("0.0.0.0:4020"));
    assert_eq!(
        Instance::by_hand(&dir.args()).addrs,
        [addr("127.0.0.1:4020")]
    );
    // an explicit port is the only one looked at
    let found = Instance::by_hand(&InstanceArgs {
        port: Some(4022),
        ..dir.args()
    });
    assert_eq!(found.addrs, [addr("127.0.0.1:4022")]);
    // forgotten when the server stops: port 4021 may be the one of another
    drop(recorded);
    let found = Instance::by_hand(&dir.args());
    assert_eq!(found.addrs, []);
    assert!(found.not_running().contains(&*dir.0.to_string_lossy()));
}

#[test]
fn a_stopping_server_keeps_the_address_of_the_next_one_896() {
    let dir = Dir::new("next", "");
    let old = Listening::record(&dir.0, addr("127.0.0.1:4060"));
    let next = Listening::record(&dir.0, addr("127.0.0.1:4061"));
    drop(old);
    assert_eq!(Listening::read(&dir.0), Some(addr("127.0.0.1:4061")));
    drop(next);
    assert_eq!(Listening::read(&dir.0), None);
}

#[test]
fn the_address_left_by_a_killed_server_is_ignored_896() {
    let dir = Dir::new("killed", "");
    let write = |text: String| std::fs::write(dir.0.join(ADDRESS_FILE), text).unwrap();
    write(format!("127.0.0.1:4070 {}", std::process::id()));
    assert_eq!(Listening::read(&dir.0), Some(addr("127.0.0.1:4070")));
    write(format!("127.0.0.1:4070 {}", u32::MAX));
    assert_eq!(Listening::read(&dir.0), None);
    write("127.0.0.1:4070".into());
    assert_eq!(Listening::read(&dir.0), None);
}

#[test]
fn an_invalid_config_toml_does_not_hide_the_server_896() {
    let dir = Dir::new("invalid", "port = = 1\n");
    let _recorded = Listening::record(&dir.0, addr("127.0.0.1:4030"));
    let found = Instance::by_hand(&dir.args());
    assert_eq!(found.addrs[0], addr("127.0.0.1:4030"));
}

#[test]
fn listening_everywhere_is_reached_on_loopback_896() {
    let ip = |s: &str| reachable(s.parse().unwrap()).to_string();
    assert_eq!(ip("0.0.0.0"), "127.0.0.1");
    assert_eq!(ip("::"), "::1");
    assert_eq!(ip("192.0.2.7"), "192.0.2.7");
    assert_eq!(ip("2001:db8::1"), "2001:db8::1");
}

#[test]
fn the_started_unit_wins_then_the_system_one_896() {
    let system = |active| unit(Scope::System, active, 3000);
    let user = |active| unit(Scope::User, active, 3000);
    let scope = |units: Vec<Unit>| select(units, &InstanceArgs::default()).map(|u| u.scope);
    assert_eq!(scope(vec![]), None);
    assert_eq!(scope(vec![system(true), user(true)]), Some(Scope::System));
    assert_eq!(scope(vec![system(false), user(true)]), Some(Scope::User));
    assert_eq!(scope(vec![system(false), user(false)]), Some(Scope::System));
}

#[test]
fn a_service_on_another_port_or_data_dir_is_never_touched_896() {
    // one `Dir` only: two in a thread would lock TEST_ENV twice, a deadlock
    let other = Dir::new("other", "port = 3000\n");
    let own = other.0.join("own");
    let service = Unit {
        data_dir: Some(own.clone()),
        ..unit(Scope::System, true, 3000)
    };
    let selected = |port, data_dir: Option<&PathBuf>| {
        let args = InstanceArgs {
            port,
            data_dir: data_dir.cloned(),
            token: None,
        };
        select(vec![service.clone()], &args).is_some()
    };
    assert!(selected(None, None));
    assert!(selected(Some(3000), None));
    assert!(!selected(Some(8799), None));
    assert!(selected(None, Some(&own)));
    assert!(selected(Some(3000), Some(&own)));
    assert!(!selected(Some(8799), Some(&own)));
    // same port, another directory
    assert!(!selected(None, Some(&other.0)));
    assert!(!selected(Some(3000), Some(&other.0)));

    let found = Instance::resolve(&other.args(), vec![service.clone()]);
    assert_eq!((found.unit, found.addrs), (None, vec![]));
}

#[test]
fn a_data_dir_is_recognised_however_it_is_written_896() {
    let dir = Dir::new("written", "");
    let logs = dir.0.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    assert!(same_dir(&dir.0, &logs.join("..")));
    assert!(!same_dir(&dir.0, &logs));
    // not created yet
    let missing = dir.0.join("missing");
    assert!(same_dir(&missing, &missing.join("")));
    assert!(!same_dir(&missing, &dir.0.join("missing-too")));
}

#[test]
fn a_unit_without_a_data_dir_uses_the_default_one_896() {
    let service = unit(Scope::User, true, 3000);
    let args = InstanceArgs {
        data_dir: Some(crate::config::default_data_dir()),
        ..Default::default()
    };
    assert!(select(vec![service], &args).is_some());
}

#[test]
fn a_started_service_gives_its_port_data_and_token_896() {
    let dir = Dir::new("unit", "[settings.system]\naccess_token = \"of-unit\"\n");
    let service = Unit {
        data_dir: Some(dir.0.clone()),
        ..unit(Scope::System, true, 4050)
    };
    let args = InstanceArgs {
        port: Some(4050),
        ..Default::default()
    };
    let found = Instance::resolve(&args, vec![service.clone()]);
    assert_eq!(found.active_unit(), Some(&service));
    assert_eq!(found.addrs, [addr("127.0.0.1:4050")]);
    assert_eq!(found.token.as_deref(), Some("of-unit"));

    let stopped = Unit {
        active: false,
        ..service
    };
    let found = Instance::resolve(&args, vec![stopped]);
    assert!(found.unit.is_some() && found.active_unit().is_none());
    assert_ne!(found.token.as_deref(), Some("of-unit"));
}

#[test]
fn a_server_out_of_reach_of_loopback_is_explained_896() {
    let refused = |target: &str| {
        let reply = Reply {
            status: 403,
            body: serde_json::json!({ "error": "only reachable from the machine" }),
        };
        accepted(reply, addr(target)).unwrap_err().to_string()
    };
    for target in ["192.0.2.7:3000", "[2001:db8::1]:3000"] {
        let why = refused(target);
        let ip = addr(target).ip().to_string();
        assert!(why.contains(&format!("listens on {ip} only")), "{why}");
        assert!(why.contains("127.0.0.1 or 0.0.0.0"), "{why}");
    }
    for target in ["127.0.0.1:3000", "[::1]:3000"] {
        assert_eq!(
            refused(target),
            "only reachable from the machine (HTTP 403)"
        );
    }
}

#[test]
fn a_server_that_wants_another_token_still_runs_896() {
    let auris = server(|head| {
        if head.starts_with("GET /api/auth/status") {
            "200 OK\r\n\r\n{\"required\":true,\"authenticated\":false}".into()
        } else if head.contains("Bearer good") {
            "200 OK\r\n\r\n{\"name\":\"Auris\",\"version\":\"1\"}".into()
        } else {
            "401 Unauthorized\r\n\r\n{\"error\":\"auth required\"}".into()
        }
    });
    let running = at(auris, None).running().unwrap();
    assert!(running.info.is_none());
    let running = at(auris, Some("good")).running().unwrap();
    assert_eq!(running.info.unwrap().version, "1");

    for body in ["{}", "{\"required\":true}", "{\"authenticated\":true}"] {
        let other = server(move |_| format!("401 Unauthorized\r\n\r\n{body}"));
        assert!(at(other, None).running().is_none(), "{body}");
    }
}

#[test]
fn the_journal_is_the_one_of_the_server_that_ran_last_896() {
    let running = server(|_| "200 OK\r\n\r\n{\"name\":\"Auris\"}".into());
    let stopped = server(|_| "404 Not Found\r\n\r\n".into());
    let journal = |addr, active| {
        let mut instance = at(addr, None);
        instance.unit = Some(unit(Scope::System, active, 3000));
        instance.journal().is_some()
    };
    assert!(journal(running, true));
    assert!(journal(stopped, true));
    assert!(journal(stopped, false));
    // started by hand next to the stopped service
    assert!(!journal(running, false));
    assert!(at(stopped, None).journal().is_none());
}

#[test]
fn refusals_are_explained_896() {
    let server = server(|head| {
        let path = head.split_whitespace().nth(1).unwrap_or("");
        match path {
            "/ok" => "200 OK\r\n\r\n{\"pid\":1}",
            "/401" => "401 Unauthorized\r\n\r\n{}",
            "/404" => "404 Not Found\r\n\r\n",
            _ => "400 Bad Request\r\n\r\n{\"error\":\"line 3\"}",
        }
        .into()
    });
    let instance = at(server, None);
    let post = |path| instance.post(server, path, PROBE_TIMEOUT);
    assert_eq!(post("/ok").unwrap()["pid"], 1);
    let why = |path| post(path).unwrap_err().to_string();
    assert!(why("/401").contains("--token"));
    assert!(why("/404").contains("too old"));
    assert!(why("/400").contains("line 3"));
}
