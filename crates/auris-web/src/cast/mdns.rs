//! Hand-rolled mDNS query builder, DNS response parser, and Cast device correlation.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};

use serde::{Deserialize, Serialize};

use super::protocol::CAST_PORT;

pub const MDNS_GROUP: IpAddr = IpAddr::V4(Ipv4Addr::new(224, 0, 0, 251));
pub const MDNS_PORT: u16 = 5353;
pub const GOOGLECAST_SERVICE: &str = "_googlecast._tcp.local.";

/// DNS QNAME encoding: dot-separated labels, length-prefixed, root = 0.
pub fn qname_encode(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            continue;
        }
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    out
}

/// mDNS PTR query for `service` (QU bit set: answers come back unicast,
/// so we can send from an ephemeral port even when 5353 is taken).
pub fn build_mdns_query(service: &str) -> Vec<u8> {
    let mut msg = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    msg.extend_from_slice(&qname_encode(service));
    msg.extend_from_slice(&12u16.to_be_bytes()); // QTYPE PTR
    msg.extend_from_slice(&0x8001u16.to_be_bytes()); // QCLASS IN | QU
    msg
}

/// One DNS resource record (answers only; questions are skipped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DnsRecord {
    Ptr {
        name: String,
        target: String,
    },
    Srv {
        name: String,
        port: u16,
        target: String,
    },
    Txt {
        name: String,
        items: Vec<String>,
    },
    A {
        name: String,
        addr: [u8; 4],
    },
    Other {
        name: String,
        rtype: u16,
    },
}

/// Reads a (possibly compressed) DNS name at `off`; returns (name, next
/// offset after the name in the original stream). Pointer loop guarded.
fn read_name(buf: &[u8], off: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut o = off;
    let mut next: Option<usize> = None;
    let mut jumps = 0usize;
    loop {
        let b = *buf.get(o)?;
        if b & 0xC0 == 0xC0 {
            let ptr = (((b & 0x3F) as usize) << 8) | (*buf.get(o + 1)? as usize);
            next.get_or_insert(o + 2);
            jumps += 1;
            if jumps > 16 {
                return None; // pointer loop
            }
            o = ptr;
        } else if b == 0 {
            let ret_off = next.unwrap_or(o + 1);
            let mut name = labels.join(".");
            if !name.is_empty() {
                name.push('.');
            }
            return Some((name, ret_off));
        } else {
            let l = b as usize;
            let label = buf.get(o + 1..o + 1 + l)?;
            labels.push(String::from_utf8_lossy(label).into_owned());
            o += 1 + l;
        }
    }
}

fn parse_txt_rdata(rdata: &[u8]) -> Option<Vec<String>> {
    let mut items = Vec::new();
    let mut i = 0usize;
    while i < rdata.len() {
        let l = rdata[i] as usize;
        i += 1;
        let slice = rdata.get(i..i + l)?;
        items.push(String::from_utf8_lossy(slice).into_owned());
        i += l;
    }
    Some(items)
}

fn parse_record(bytes: &[u8], off: usize) -> Option<(DnsRecord, usize)> {
    let (name, o) = read_name(bytes, off)?;
    let hdr = bytes.get(o..o + 10)?;
    let rtype = u16::from_be_bytes([hdr[0], hdr[1]]);
    let rdlen = u16::from_be_bytes([hdr[8], hdr[9]]) as usize;
    let rdata_off = o + 10;
    let rdata = bytes.get(rdata_off..rdata_off + rdlen)?;
    let rec = match rtype {
        12 => DnsRecord::Ptr {
            name,
            target: read_name(bytes, rdata_off)?.0,
        },
        33 => {
            if rdlen < 6 {
                return None;
            }
            DnsRecord::Srv {
                name,
                port: u16::from_be_bytes([rdata[4], rdata[5]]),
                target: read_name(bytes, rdata_off + 6)?.0,
            }
        }
        16 => DnsRecord::Txt {
            name,
            items: parse_txt_rdata(rdata)?,
        },
        1 if rdlen == 4 => DnsRecord::A {
            name,
            addr: [rdata[0], rdata[1], rdata[2], rdata[3]],
        },
        other => DnsRecord::Other { name, rtype: other },
    };
    Some((rec, rdata_off + rdlen))
}

/// Parses a full DNS message (header + questions + answers), following
/// name compression pointers (0xC0). `None` if malformed.
pub fn parse_dns_message(bytes: &[u8]) -> Option<Vec<DnsRecord>> {
    if bytes.len() < 12 {
        return None;
    }
    let count = |idx: usize| u16::from_be_bytes([bytes[idx], bytes[idx + 1]]) as usize;
    let qd = count(4);
    let total_rr = count(6) + count(8) + count(10);
    let mut off = 12usize;
    // skip questions
    for _ in 0..qd {
        let (_, o) = read_name(bytes, off)?;
        off = o + 4; // qtype + qclass
        if bytes.len() < off {
            return None;
        }
    }
    let mut recs = Vec::with_capacity(total_rr);
    for _ in 0..total_rr {
        let (rec, next_off) = parse_record(bytes, off)?;
        recs.push(rec);
        off = next_off;
    }
    Some(recs)
}

/// A Chromecast discovered via mDNS (or added manually by IP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastDevice {
    /// Stable id: TXT `id=` if present, else the instance name.
    pub id: String,
    /// Friendly name (TXT `fn=`).
    pub name: String,
    pub host: String,
    #[serde(default = "default_cast_port")]
    pub port: u16,
    /// Model (TXT `md=`), e.g. "Chromecast Ultra".
    #[serde(default)]
    pub model: String,
    /// Raw TXT items (`key=value`).
    #[serde(default)]
    pub txt: Vec<String>,
}

fn default_cast_port() -> u16 {
    CAST_PORT
}

/// `key=value` lookup in TXT items.
pub fn txt_get<'a>(items: &'a [String], key: &str) -> Option<&'a str> {
    items.iter().find_map(|it| {
        let (k, v) = it.split_once('=')?;
        (k == key).then_some(v)
    })
}

fn norm_dns_name(s: &str) -> String {
    s.trim_end_matches('.').to_ascii_lowercase()
}

/// Correlates PTR/SRV/TXT/A records into Cast devices
/// (only instances of [`GOOGLECAST_SERVICE`]).
pub fn devices_from_records(recs: &[DnsRecord]) -> Vec<CastDevice> {
    let svc = norm_dns_name(GOOGLECAST_SERVICE);
    let mut instances: Vec<String> = Vec::new();
    let mut srv: HashMap<String, (u16, String)> = HashMap::new();
    let mut txt: HashMap<String, Vec<String>> = HashMap::new();
    let mut a: HashMap<String, [u8; 4]> = HashMap::new();
    for r in recs {
        match r {
            DnsRecord::Ptr { name, target }
                if norm_dns_name(name) == svc && !instances.contains(target) =>
            {
                instances.push(target.clone());
            }
            DnsRecord::Srv { name, port, target } => {
                srv.insert(norm_dns_name(name), (*port, target.clone()));
            }
            DnsRecord::Txt { name, items } => {
                txt.insert(norm_dns_name(name), items.clone());
            }
            DnsRecord::A { name, addr } => {
                a.insert(norm_dns_name(name), *addr);
            }
            DnsRecord::Ptr { .. } | DnsRecord::Other { .. } => {}
        }
    }
    instances
        .into_iter()
        .filter_map(|inst| {
            let inst_key = norm_dns_name(&inst);
            let (port, target) = srv.get(&inst_key)?; // no SRV -> no channel endpoint
            let items = txt.get(&inst_key).cloned().unwrap_or_default();
            let host = match a.get(&norm_dns_name(target)) {
                Some(ip) => Ipv4Addr::from(*ip).to_string(),
                None => target.trim_end_matches('.').to_string(),
            };
            let name = txt_get(&items, "fn")
                .map(str::to_string)
                .unwrap_or_else(|| inst.split('.').next().unwrap_or(&inst).to_string());
            Some(CastDevice {
                id: txt_get(&items, "id")
                    .map(str::to_string)
                    .unwrap_or_else(|| inst.clone()),
                name,
                host,
                port: *port,
                model: txt_get(&items, "md").unwrap_or("").to_string(),
                txt: items,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qname_encode_28() {
        assert_eq!(
            qname_encode("_googlecast._tcp.local."),
            b"\x0b_googlecast\x04_tcp\x05local\x00".to_vec()
        );
        assert_eq!(qname_encode("local"), b"\x05local\x00".to_vec());
    }

    #[test]
    fn build_mdns_query_28() {
        let q = build_mdns_query(GOOGLECAST_SERVICE);
        assert_eq!(&q[0..2], &[0, 0]);
        assert_eq!(&q[4..6], &[0, 1]);
        assert_eq!(&q[6..12], &[0, 0, 0, 0, 0, 0]);
        let qname = qname_encode(GOOGLECAST_SERVICE);
        assert!(q[12..12 + qname.len()] == qname[..]);
        let tail = &q[12 + qname.len()..];
        assert_eq!(tail, &[0x00, 0x0C, 0x80, 0x01]);
    }

    fn build_response(answers: &[(String, u16, Vec<u8>)]) -> Vec<u8> {
        let mut msg = vec![0xAB, 0xCD, 0x81, 0x80, 0, 0, 0, 0, 0, 0, 0, 0];
        let an = answers.len() as u16;
        msg[6] = (an >> 8) as u8;
        msg[7] = an as u8;
        for (name, rtype, rdata) in answers {
            msg.extend_from_slice(&qname_encode(name));
            msg.extend_from_slice(&rtype.to_be_bytes());
            msg.extend_from_slice(&1u16.to_be_bytes());
            msg.extend_from_slice(&300u32.to_be_bytes());
            msg.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
            msg.extend_from_slice(rdata);
        }
        msg
    }

    #[test]
    fn parse_dns_ptr_srv_txt_a_28() {
        let svc = GOOGLECAST_SERVICE;
        let inst = "Salle TV-abcdef._googlecast._tcp.local.";
        let host = "salle-tv-abcdef.local.";
        let ptr_rdata = qname_encode(inst);
        let mut srv_rdata = vec![0, 0, 0, 10];
        srv_rdata.extend_from_slice(&8009u16.to_be_bytes());
        srv_rdata.extend_from_slice(&qname_encode(host));
        let mut txt_rdata = Vec::new();
        for item in ["fn=Salle TV", "md=Chromecast", "id=abcdef123456"] {
            txt_rdata.push(item.len() as u8);
            txt_rdata.extend_from_slice(item.as_bytes());
        }
        let msg = build_response(&[
            (svc.to_string(), 12, ptr_rdata),
            (inst.to_string(), 33, srv_rdata),
            (inst.to_string(), 16, txt_rdata),
            (host.to_string(), 1, vec![192, 168, 1, 50]),
        ]);
        let recs = parse_dns_message(&msg).unwrap();
        assert_eq!(recs.len(), 4);
        let devs = devices_from_records(&recs);
        assert_eq!(devs.len(), 1);
        let d = &devs[0];
        assert_eq!(d.name, "Salle TV");
        assert_eq!(d.host, "192.168.1.50");
        assert_eq!(d.port, 8009);
        assert_eq!(d.model, "Chromecast");
        assert_eq!(d.id, "abcdef123456");
    }

    #[test]
    fn parse_dns_compression_pointer_28() {
        let mut msg = vec![0, 0, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
        let qname = qname_encode(GOOGLECAST_SERVICE);
        msg.extend_from_slice(&qname);
        msg.extend_from_slice(&12u16.to_be_bytes());
        msg.extend_from_slice(&0x8001u16.to_be_bytes());
        msg.extend_from_slice(&[0xC0, 0x0C]);
        msg.extend_from_slice(&12u16.to_be_bytes());
        msg.extend_from_slice(&1u16.to_be_bytes());
        msg.extend_from_slice(&60u32.to_be_bytes());
        let rdata_off = msg.len() + 2;
        msg.extend_from_slice(&2u16.to_be_bytes());
        msg.extend_from_slice(&[0xC0, 24]);
        let rdlen = (msg.len() - rdata_off) as u16;
        msg[rdata_off - 2] = (rdlen >> 8) as u8;
        msg[rdata_off - 1] = rdlen as u8;
        let recs = parse_dns_message(&msg).unwrap();
        assert_eq!(
            recs,
            vec![DnsRecord::Ptr {
                name: GOOGLECAST_SERVICE.to_string(),
                target: "_tcp.local.".to_string(),
            }]
        );
    }

    #[test]
    fn parse_dns_garbage_28() {
        assert!(parse_dns_message(&[]).is_none());
        assert!(parse_dns_message(&[0; 5]).is_none());
        assert!(parse_dns_message(&[0, 0, 0x81, 0x80, 0, 0, 0, 1, 0, 0, 0, 0, 0xFF]).is_none());
    }

    #[test]
    fn txt_get_28() {
        let items = vec!["fn=Salle TV".to_string(), "md=Chromecast".to_string()];
        assert_eq!(txt_get(&items, "fn"), Some("Salle TV"));
        assert_eq!(txt_get(&items, "md"), Some("Chromecast"));
        assert_eq!(txt_get(&items, "id"), None);
        assert_eq!(txt_get(&[], "fn"), None);
    }

    #[test]
    fn devices_from_records_ignores_other_services_28() {
        let recs = vec![
            DnsRecord::Ptr {
                name: "_spotify-connect._tcp.local.".into(),
                target: "x._spotify-connect._tcp.local.".into(),
            },
            DnsRecord::Srv {
                name: "x._spotify-connect._tcp.local.".into(),
                port: 5000,
                target: "x.local.".into(),
            },
        ];
        assert!(devices_from_records(&recs).is_empty());
        let recs2 = vec![DnsRecord::Srv {
            name: "y._googlecast._tcp.local.".into(),
            port: 8009,
            target: "y.local.".into(),
        }];
        assert!(devices_from_records(&recs2).is_empty());
    }
}
