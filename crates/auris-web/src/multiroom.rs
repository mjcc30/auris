//! Multiroom / "Grouping" — #23.
//!
//! - Discovery of Auris instances on the LAN: JSON beacon in UDP multicast
//!   (239.255.255.251:3011) every 20 s, peer cache (TTL 60 s).
//! - Named groups persisted in `<data-dir>/multiroom.json`.
//! - Snapcast-style lightweight synchronized playback: the initiator (master
//!   clock) sends each peer a `start_at_ms` expressed in the peer's clock
//!   (offset estimated via `/api/multiroom/clock`); each peer starts at
//!   that time then locks position (seek).
//! - Volume per zone (peer) and per group.

use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};

use crate::AppState;
use auris_core::{MutexExt, json_store};

mod beacon;
mod handlers;
mod peer_auth;
mod sync;

pub use beacon::spawn_beacon;
pub(crate) use handlers::router;
pub(crate) use peer_auth::require_peer;

const MCAST: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 251);
const MCAST_PORT: u16 = 3011;
const BEACON_PERIOD: Duration = Duration::from_secs(20);
const PEER_TTL: Duration = Duration::from_secs(75);
const MAX_PEERS: usize = 64;

// ---------- models ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerInfo {
    pub id: String,
    pub name: String,
    /// Peer API base URL (`http://<ip>:<port>`).
    pub base: String,
    pub version: String,
    pub ts_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    /// member peer ids (local id = "this device").
    pub members: Vec<String>,
}

/// Clock offset of a peer (#94): measured by NTP-like probes on
/// `/api/multiroom/clock`, we keep the sample with minimal RTT.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PeerClock {
    /// peer clock - local clock, in ms.
    pub offset_ms: i64,
    /// RTT of the retained sample, in ms.
    pub rtt_ms: u64,
    /// local timestamp (unix ms) of the measurement.
    pub measured_ms: u64,
}

impl PeerClock {
    /// Age of the measurement in ms (saturated at 0).
    pub fn age_ms(&self) -> u64 {
        now_ms().saturating_sub(self.measured_ms)
    }
    /// Measurement still fresh (< 10 s): reusable without re-probing.
    pub fn fresh(&self) -> bool {
        self.age_ms() < 10_000
    }
}

/// A peer's clock as seen by the UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerClockInfo {
    pub peer_id: String,
    pub offset_ms: i64,
    pub rtt_ms: u64,
    pub age_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiroomState {
    pub self_id: String,
    pub self_name: String,
    pub peers: Vec<PeerInfo>,
    pub groups: Vec<Group>,
    /// Measured clock offsets per peer (#94) — empty if never probed.
    #[serde(default)]
    pub clocks: Vec<PeerClockInfo>,
}

pub struct MultiroomHub {
    pub self_id: String,
    pub peers: Mutex<HashMap<String, (PeerInfo, Instant)>>,
    /// None when the file could not be read: it is then never written.
    groups_path: Option<PathBuf>,
    groups: Mutex<Vec<Group>>,
    /// Measured clock offsets (#94), refreshed by the beacon.
    pub clocks: Mutex<HashMap<String, PeerClock>>,
    /// Proof of the access token between two Auris (#991).
    auth: peer_auth::PeerAuth,
}

impl MultiroomHub {
    pub fn new(data_dir: PathBuf, self_id: String) -> Self {
        let path = data_dir.join("multiroom.json");
        let (groups, groups_path) = match json_store::load(&path) {
            Ok(groups) => (groups, Some(path)),
            Err(_) => (Vec::new(), None),
        };
        MultiroomHub {
            self_id,
            peers: Mutex::new(HashMap::new()),
            groups_path,
            groups: Mutex::new(groups),
            clocks: Mutex::new(HashMap::new()),
            auth: peer_auth::PeerAuth::new(),
        }
    }

    /// Known clock offset for a peer (None if never measured).
    pub fn peer_clock(&self, id: &str) -> Option<PeerClock> {
        self.clocks.lock_or_recover().get(id).copied()
    }

    pub fn set_peer_clock(&self, id: &str, c: PeerClock) {
        self.clocks.lock_or_recover().insert(id.to_string(), c);
    }

    /// All measured clocks, for the UI.
    pub fn clock_infos(&self) -> Vec<PeerClockInfo> {
        let m = self.clocks.lock_or_recover();
        let mut v: Vec<PeerClockInfo> = m
            .iter()
            .map(|(id, c)| PeerClockInfo {
                peer_id: id.clone(),
                offset_ms: c.offset_ms,
                rtt_ms: c.rtt_ms,
                age_ms: c.age_ms(),
            })
            .collect();
        v.sort_by(|a, b| a.peer_id.cmp(&b.peer_id));
        v
    }

    /// Records a beacon. Beacons are unauthenticated, so the cache is capped:
    /// once full, only a group member gets in, in place of a non-member.
    pub fn upsert_peer(&self, p: PeerInfo) {
        let members = self.member_ids();
        let mut m = self.peers.lock_or_recover();
        if m.len() >= MAX_PEERS && !m.contains_key(&p.id) {
            let cutoff = Instant::now() - PEER_TTL;
            m.retain(|_, (_, seen)| *seen > cutoff);
            if m.len() >= MAX_PEERS {
                let victim = m.keys().find(|id| !members.contains(*id)).cloned();
                match victim {
                    Some(v) if members.contains(&p.id) => m.remove(&v),
                    _ => return,
                };
            }
        }
        m.insert(p.id.clone(), (p, Instant::now()));
    }

    fn member_ids(&self) -> HashSet<String> {
        let groups = self.groups.lock_or_recover();
        groups.iter().flat_map(|g| g.members.clone()).collect()
    }

    pub fn peers(&self) -> Vec<PeerInfo> {
        let cutoff = Instant::now() - PEER_TTL;
        let mut m = self.peers.lock_or_recover();
        m.retain(|_, (_, seen)| *seen > cutoff);
        let mut v: Vec<PeerInfo> = m.values().map(|(p, _)| p.clone()).collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }

    /// Peers whose clock the background thread keeps measuring.
    pub fn probe_targets(&self) -> Vec<PeerInfo> {
        let members = self.member_ids();
        let mut peers = self.peers();
        peers.retain(|p| members.contains(&p.id));
        peers
    }

    pub fn groups(&self) -> Vec<Group> {
        self.groups.lock_or_recover().clone()
    }

    fn save_groups(&self) {
        let Some(path) = &self.groups_path else {
            return;
        };
        // held while writing: an older list must not land last
        let groups = self.groups.lock_or_recover();
        if let Err(e) = json_store::save(path, &*groups) {
            tracing::error!("multiroom: groupes non enregistrés: {e}");
        }
    }

    pub fn create_group(&self, name: &str) -> Group {
        let g = Group {
            id: new_id("grp", name),
            name: name.trim().to_string(),
            members: vec![self.self_id.clone()],
        };
        self.groups.lock_or_recover().push(g.clone());
        self.save_groups();
        g
    }

    pub fn delete_group(&self, id: &str) -> bool {
        let mut g = self.groups.lock_or_recover();
        let n = g.len();
        g.retain(|x| x.id != id);
        let removed = g.len() != n;
        drop(g);
        if removed {
            self.save_groups();
        }
        removed
    }

    pub fn set_member(&self, group_id: &str, member: &str, add: bool) -> Option<Group> {
        let mut g = self.groups.lock_or_recover();
        let grp = g.iter_mut().find(|x| x.id == group_id)?;
        if add {
            if !grp.members.contains(&member.to_string()) {
                grp.members.push(member.to_string());
            }
        } else {
            grp.members.retain(|m| m != member);
        }
        let out = grp.clone();
        drop(g);
        self.save_groups();
        Some(out)
    }
}

/// stable id: md5 of the name + timestamp, formatted UUID-like.
pub fn new_id(prefix: &str, seed: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut m = Md5::new();
    m.update(format!("{prefix}|{seed}|{nanos}"));
    let h = format!("{:x}", m.finalize());
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// persistent peer id (`<data-dir>/peer_id`), created on first use.
pub fn peer_id(data_dir: &std::path::Path) -> String {
    let f = data_dir.join("peer_id");
    if let Ok(id) = std::fs::read_to_string(&f) {
        let id = id.trim().to_string();
        if !id.is_empty() {
            return id;
        }
    }
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "auris".into());
    let id = new_id("peer", &format!("{host}|{}", data_dir.display()));
    if let Err(e) = auris_core::write_atomic(&f, id.as_bytes()) {
        tracing::warn!("multiroom: {} non enregistré: {e}", f.display());
    }
    id
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---------- tests ----------

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("auris-mr-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn peer_id_stable() {
        let d = tmp_dir("pid");
        let a = peer_id(&d);
        let b = peer_id(&d);
        assert_eq!(a, b);
        assert_eq!(a.len(), 36);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn peer_clock_freshness() {
        let fresh = PeerClock {
            offset_ms: 3,
            rtt_ms: 8,
            measured_ms: now_ms(),
        };
        assert!(fresh.fresh());
        let stale = PeerClock {
            offset_ms: 3,
            rtt_ms: 8,
            measured_ms: now_ms().saturating_sub(60_000),
        };
        assert!(!stale.fresh());
        assert!(stale.age_ms() >= 60_000);
    }

    #[test]
    fn hub_cache_horloges() {
        let d = tmp_dir("clk");
        let hub = MultiroomHub::new(d.clone(), "self".into());
        assert!(hub.peer_clock("p1").is_none());
        hub.set_peer_clock(
            "p1",
            PeerClock {
                offset_ms: -4,
                rtt_ms: 6,
                measured_ms: now_ms(),
            },
        );
        let c = hub.peer_clock("p1").unwrap();
        assert_eq!(c.offset_ms, -4);
        let infos = hub.clock_infos();
        assert_eq!(infos.len(), 1);
        assert_eq!(infos[0].peer_id, "p1");
        assert_eq!(infos[0].rtt_ms, 6);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn groups_persist_roundtrip() {
        let d = tmp_dir("grp");
        let hub = MultiroomHub::new(d.clone(), "self".into());
        let g = hub.create_group("Salon + Cuisine");
        assert_eq!(g.members, vec!["self".to_string()]);
        hub.set_member(&g.id, "peer-1", true);
        hub.set_member(&g.id, "peer-2", true);
        hub.set_member(&g.id, "peer-1", false);
        // reload from disk
        let hub2 = MultiroomHub::new(d.clone(), "self".into());
        let gs = hub2.groups();
        assert_eq!(gs.len(), 1);
        assert_eq!(gs[0].name, "Salon + Cuisine");
        assert_eq!(
            gs[0].members,
            vec!["self".to_string(), "peer-2".to_string()]
        );
        assert!(hub2.delete_group(&g.id));
        assert!(!hub2.delete_group(&g.id));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn beacon_json_roundtrip() {
        let p = PeerInfo {
            id: "abc".into(),
            name: "Salon".into(),
            base: "http://192.168.1.10:3000".into(),
            version: "0.1.0".into(),
            ts_ms: 123,
        };
        let txt = serde_json::to_string(&p).unwrap();
        let q: PeerInfo = serde_json::from_str(&txt).unwrap();
        assert_eq!(q.id, "abc");
        assert_eq!(q.base, "http://192.168.1.10:3000");
    }

    fn peer(id: &str) -> PeerInfo {
        PeerInfo {
            id: id.into(),
            name: id.into(),
            base: "b".into(),
            version: "v".into(),
            ts_ms: 0,
        }
    }

    #[test]
    fn only_group_members_are_probed() {
        let d = tmp_dir("probe");
        let hub = MultiroomHub::new(d.clone(), "self".into());
        let g = hub.create_group("g");
        hub.set_member(&g.id, "member", true);
        hub.upsert_peer(peer("member"));
        hub.upsert_peer(peer("stranger"));
        let ids: Vec<String> = hub.probe_targets().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, vec!["member".to_string()]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn peer_cache_is_capped_but_admits_group_members() {
        let d = tmp_dir("cap");
        let hub = MultiroomHub::new(d.clone(), "self".into());
        let g = hub.create_group("g");
        hub.set_member(&g.id, "member", true);
        for i in 0..100 {
            hub.upsert_peer(peer(&format!("fake-{i}")));
        }
        assert_eq!(hub.peers().len(), 64);
        hub.upsert_peer(peer("member"));
        assert_eq!(hub.peers().len(), 64);
        assert!(hub.peers().iter().any(|p| p.id == "member"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn peer_ttl_expiry() {
        let d = tmp_dir("ttl");
        let hub = MultiroomHub::new(d.clone(), "self".into());
        hub.upsert_peer(PeerInfo {
            id: "p1".into(),
            name: "n".into(),
            base: "b".into(),
            version: "v".into(),
            ts_ms: 0,
        });
        assert_eq!(hub.peers().len(), 1);
        // expire manually
        {
            let mut m = hub.peers.lock().unwrap();
            if let Some((_, seen)) = m.get_mut("p1") {
                *seen = Instant::now() - PEER_TTL - Duration::from_secs(1);
            }
        }
        assert_eq!(hub.peers().len(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
