//! Pair, connect and the other actions wait for the answer of bluez (#1107).
//! Same fake as [`super::tests`].

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use auris_core::{AudioDeviceInfo, RwLockExt, Source};

use super::tests::{Fake, MAC, message, ok};
use super::{BluetoothHub, BtStatus};
use crate::{ApiResult, AppState};

const FAR: &str = "AA:BB:CC:00:00:02";

async fn actions(hub: &BluetoothHub) -> [(&'static str, ApiResult<BtStatus>); 6] {
    [
        ("pair", hub.pair(MAC).await),
        ("connect", hub.connect(MAC).await),
        ("disconnect", hub.disconnect(MAC).await),
        ("trust", hub.trust(MAC, true).await),
        ("untrust", hub.trust(MAC, false).await),
        ("remove", hub.remove(MAC).await),
    ]
}

fn limited(fake: &Fake, limit: Duration) -> Arc<BluetoothHub> {
    let mut hub = fake.hub();
    Arc::get_mut(&mut hub).expect("new hub").action_limit = limit;
    hub
}

#[tokio::test]
async fn pair_and_connect_wait_for_a_late_answer_1107() {
    let fake = Fake::new("late", "yes");
    fake.set("late", "");
    let hub = fake.hub();
    let answered = fake.dir.join("answered");
    ok(hub.pair(MAC).await);
    assert!(answered.exists(), "pair returned before the answer");
    std::fs::remove_file(&answered).unwrap();
    ok(hub.connect(MAC).await);
    assert!(answered.exists(), "connect returned before the answer");
}

fn bonded(fake: &Fake) -> String {
    std::fs::read_to_string(fake.dir.join("bonded")).unwrap_or_default()
}

#[tokio::test]
async fn pair_asks_only_once_the_agent_is_registered_1107() {
    let fake = Fake::new("bonded", "yes");
    ok(fake.hub().pair(MAC).await);
    assert_eq!(bonded(&fake), "yes\n", "{}", fake.commands());
    let log = fake.commands();
    assert!(
        log.contains(&format!("--agent NoInputNoOutput\npair {MAC}\nquit\n")),
        "{log}"
    );
}

#[tokio::test]
async fn a_pairing_without_a_bond_is_an_error_1107() {
    let fake = Fake::new("unbonded", "yes");
    fake.set("never-bonds", "");
    let refused = message(fake.hub().pair(MAC).await);
    assert!(refused.contains("will be forgotten"), "{refused}");
    assert!(refused.contains("pairing mode"), "{refused}");
    // a bluez that does not say `Bonded` is taken at its word
    fake.set("old-bluez", "");
    ok(fake.hub().pair(MAC).await);
}

#[tokio::test]
async fn a_pairing_tool_that_leaves_says_why_1107() {
    let fake = Fake::new("crash", "yes");
    fake.set("crash", "");
    let refused = message(fake.hub().pair(MAC).await);
    assert!(refused.ends_with("Failed to connect to D-Bus"), "{refused}");
}

#[tokio::test]
async fn connect_without_a_sound_program_says_so_1107() {
    let fake = Fake::new("no-sound", "yes");
    fake.set("no-sound", "");
    let refused = message(fake.hub().connect(MAC).await);
    assert!(
        refused.contains("PipeWire, PulseAudio or BlueALSA"),
        "{refused}"
    );
    assert!(
        refused.ends_with("br-connection-profile-unavailable]"),
        "{refused}"
    );
}

#[tokio::test]
async fn routes_give_bluetoothctl_only_a_checked_address_1107() {
    let fake = Fake::new("routes", "yes");
    let (s, _) = state(&fake, fake.hub(), "");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/api/bluetooth", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, crate::router(s)).await.unwrap() });
    let http = reqwest::Client::new();
    let post = |route: &str, mac: &str| {
        http.post(format!("{base}/{route}"))
            .json(&serde_json::json!({ "mac": mac }))
            .send()
    };
    for route in ["pair", "connect", "disconnect", "trust", "remove", "output"] {
        let refused = post(route, "+A:BB:CC:DD:EE:FF").await.unwrap();
        assert_eq!(refused.status(), 400, "{route}");
        let body = refused.text().await.unwrap();
        assert!(body.contains("invalid MAC address"), "{route}: {body}");
    }
    assert_eq!(fake.commands(), "");

    let done = post("disconnect", " aa:bb:cc:00:00:0f ").await.unwrap();
    assert_eq!(done.status(), 200);
    let log = fake.commands();
    assert!(log.starts_with("disconnect AA:BB:CC:00:00:0F\n"), "{log}");
}

#[tokio::test]
async fn a_refused_action_says_why_1107() {
    let fake = Fake::new("refuse", "yes");
    fake.set("refuse", "");
    for (verb, result) in actions(&fake.hub()).await {
        let refused = message(result);
        assert!(refused.contains("org.bluez.Error.Failed"), "{refused}");
        assert!(refused.starts_with(&format!("{verb} {MAC}")), "{refused}");
    }
}

#[tokio::test]
async fn a_forgotten_device_says_to_search_again_1107() {
    let fake = Fake::new("forgotten", "yes");
    fake.set("forgotten", "");
    for (_, result) in actions(&fake.hub()).await {
        let refused = message(result);
        assert!(refused.contains("pairing mode"), "{refused}");
        assert!(refused.contains("search again"), "{refused}");
    }
}

#[tokio::test]
async fn an_action_that_never_answers_is_stopped_1107() {
    let fake = Fake::new("silent", "yes");
    fake.set("silent", "");
    // longer than the fake takes to register its agent
    let hub = limited(&fake, Duration::from_secs(2));
    let refused = message(hub.pair(MAC).await);
    assert!(refused.contains("no answer"), "{refused}");
    // killed at the limit: gone, or a zombie waiting to be reaped
    if cfg!(target_os = "linux") {
        let pid = std::fs::read_to_string(fake.dir.join("pid")).unwrap();
        let stat = std::path::PathBuf::from(format!("/proc/{}/stat", pid.trim()));
        let running =
            || std::fs::read_to_string(&stat).is_ok_and(|s| !s.contains(") Z ") && !s.is_empty());
        for _ in 0..100 {
            if !running() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("bluetoothctl still runs");
    }
}

#[tokio::test]
async fn a_silent_bluetoothd_does_not_hold_scan_pair_or_connect_1107() {
    // `power on` is not sent to a service that does not answer `show`
    let fake = Fake::new("no-daemon-pair", "no");
    fake.set("no-daemon", "");
    let hub = fake.hub();
    let started = Instant::now();
    let refused = tokio::join!(hub.scan(true), hub.pair(MAC), hub.connect(MAC));
    assert!(started.elapsed() < Duration::from_secs(10));
    for refused in [refused.0, refused.1, refused.2].map(message) {
        assert!(refused.contains("does not answer"), "{refused}");
        assert!(refused.contains("bluetoothd"), "{refused}");
    }
    assert_eq!(fake.commands(), "show\nshow\nshow\n");
}

#[tokio::test]
async fn disconnect_without_adapter_says_why_1107() {
    // real answer with the adapter unplugged: no `Failed` line, exit code 1
    let fake = Fake::new("unplugged", "no");
    fake.set("no-adapter", "");
    let refused = message(fake.hub().disconnect(MAC).await);
    assert!(
        refused.ends_with(&format!(
            "disconnect {MAC}: No default controller available"
        )),
        "{refused}"
    );
}

#[tokio::test]
async fn auto_connect_powers_on_when_bluetoothd_starts_late_1107() {
    // longer than the limit of `show`: the start of the machine
    let fake = Fake::new("booting", "no");
    fake.set("booting", "");
    let (s, _) = state(&fake, fake.hub(), "");
    assert!(s.bt.auto_connect(&s).await.is_ok());
    assert!(fake.commands().contains("power on"), "{}", fake.commands());
}

/// A state whose engine records the outputs it is told to use.
fn state(
    fake: &Fake,
    hub: Arc<BluetoothHub>,
    preferred: &str,
) -> (AppState, Arc<Mutex<Vec<String>>>) {
    let music = fake.dir.join("music");
    std::fs::create_dir_all(&music).unwrap();
    let src = Source::new_local("local1", music.to_str().unwrap());
    let sources = Arc::new(auris_sources::SourcesManager::new(vec![src]).unwrap());
    let library =
        Arc::new(auris_library::Library::open(&fake.dir.join("db"), sources.clone()).unwrap());
    let engine = auris_player::PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(auris_updater::Updater::new(auris_updater::UpdaterConfig {
        auto_check: false,
        ..Default::default()
    }));
    let mut s = AppState::new(engine, library, sources, updater, fake.dir.clone());
    let output = AudioDeviceInfo {
        name: super::parse::mac_to_alsa(MAC),
        is_default: false,
        sample_rates: vec![48000],
        supports_i24: false,
        supports_f32: true,
        max_channels: 2,
        is_bluetooth: true,
    };
    s.device_lister = Some(Arc::new(move || vec![output.clone()]));
    let selected = Arc::new(Mutex::new(Vec::new()));
    let sink = selected.clone();
    s.player_sink = Some(Arc::new(move |device, _| {
        sink.lock().unwrap().extend(device);
    }));
    s.bt = hub;
    s.settings.write_or_recover().bluetooth.preferred = preferred.into();
    (s, selected)
}

#[tokio::test]
async fn auto_connect_does_not_select_a_device_it_could_not_connect_1107() {
    let fake = Fake::new("auto-refused", "yes");
    fake.set("offline", "");
    fake.set("refuse", "");
    let (s, selected) = state(&fake, fake.hub(), MAC);
    assert!(s.bt.auto_connect(&s).await.is_ok());
    assert!(fake.commands().contains(&format!("connect {MAC}")));
    assert_eq!(*selected.lock().unwrap(), Vec::<String>::new());
}

#[tokio::test]
async fn auto_connect_does_not_wait_for_a_device_out_of_reach_1107() {
    let fake = Fake::new("auto-far", "yes");
    fake.set("offline", "");
    fake.set("devices", &format!("Device {FAR} Far\nDevice {MAC} Near\n"));
    fake.set(&format!("slow-{FAR}"), "");
    let (s, selected) = state(&fake, limited(&fake, Duration::from_secs(8)), MAC);
    let task = tokio::spawn({
        let s = s.clone();
        async move { s.bt.auto_connect(&s).await.is_ok() }
    });
    let started = Instant::now();
    while selected.lock().unwrap().is_empty() && started.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        *selected.lock().unwrap(),
        [super::parse::mac_to_alsa(MAC)],
        "the reachable device must not wait for the other one"
    );
    assert!(!task.is_finished(), "the far device is still being tried");
    assert!(task.await.unwrap());
}
