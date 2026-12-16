//! Multicast beacon: peer discovery and clock refresh.

use std::net::{SocketAddr, UdpSocket};

use super::sync::estimate_clock_blocking;
use super::*;

/// Starts the beacon loop (send every 20 s + receive beacons from
/// other instances). Dedicated thread, never panics.
pub fn spawn_beacon(state: AppState) {
    let _ = std::thread::Builder::new()
        .name("auris-multiroom".into())
        .spawn(move || beacon_loop(state));
}

fn self_base(state: &AppState) -> String {
    let port = state
        .bound_addr
        .read()
        .unwrap()
        .map(|a| a.port())
        .unwrap_or(3000);
    let ip = state
        .bound_addr
        .read()
        .unwrap()
        .map(|a| a.ip())
        .filter(|ip| !ip.is_unspecified())
        .map(|ip| ip.to_string())
        .unwrap_or_else(crate::dlna_renderer::local_ip);
    format!("http://{ip}:{port}")
}

fn beacon_loop(state: AppState) {
    let mcast_addr = SocketAddr::new(MCAST.into(), MCAST_PORT);
    let sock = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, MCAST_PORT)) {
        Ok(s) => {
            let _ = s.join_multicast_v4(&MCAST, &Ipv4Addr::UNSPECIFIED);
            let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
            s
        }
        Err(_) => match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
            Ok(s) => {
                let _ = s.join_multicast_v4(&MCAST, &Ipv4Addr::UNSPECIFIED);
                s
            }
            Err(e) => {
                tracing::warn!("multiroom: socket multicast indisponible: {e}");
                return;
            }
        },
    };
    let receiving = sock
        .local_addr()
        .map(|a| a.port() == MCAST_PORT)
        .unwrap_or(false);
    let mut buf = [0u8; 2048];
    let mut last_beacon = Instant::now() - BEACON_PERIOD;
    // Refreshes the clock offsets of online peers every 5 s (#94).
    let mut last_clock = Instant::now() - Duration::from_secs(5);
    loop {
        if last_clock.elapsed() >= Duration::from_secs(5) {
            last_clock = Instant::now();
            for p in state.multiroom.probe_targets() {
                if let Some(c) = estimate_clock_blocking(&p.base) {
                    state.multiroom.set_peer_clock(&p.id, c);
                }
            }
        }
        if last_beacon.elapsed() >= BEACON_PERIOD {
            let beacon = PeerInfo {
                id: state.multiroom.self_id.clone(),
                name: crate::dlna_renderer::friendly_name(&state),
                base: self_base(&state),
                version: env!("CARGO_PKG_VERSION").to_string(),
                ts_ms: now_ms(),
            };
            if let Ok(txt) = serde_json::to_string(&beacon) {
                let _ = sock.send_to(txt.as_bytes(), mcast_addr);
            }
            last_beacon = Instant::now();
        }
        if !receiving {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        match sock.recv_from(&mut buf) {
            Ok((n, _)) => {
                if let Ok(p) = serde_json::from_slice::<PeerInfo>(&buf[..n])
                    && p.id != state.multiroom.self_id
                {
                    state.multiroom.upsert_peer(p);
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => std::thread::sleep(Duration::from_secs(2)),
        }
    }
}
