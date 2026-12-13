//! Chromecast remote audio output (CastV2 protocol) — #28.
//!
//! Discovery: mDNS query for `_googlecast._tcp.local.` (hand-rolled DNS
//! codec, no extra crate — see [`build_mdns_query`] / [`parse_dns_message`]).
//! Channel: TLS to `<host>:8009`, framed protobuf `CastMessage`
//! (`cast_channel.proto`, hand-rolled — see [`encode_message`] /
//! [`decode_frame`]). The Default Media Receiver (app id
//! `CC1AD845`) plays a media URL: Auris serves a live PCM stream over HTTP
//! (`/cast/stream`, public route like the DLNA speaker — the receiver sends
//! no credentials) and `LOAD`s it with `streamType: LIVE` and content type
//! `audio/L16; rate=…; channels=2`.
//!
//! The audio itself is the engine's "Play here" path: in cast mode the local
//! DAC is muted and the post-gain f32 PCM is published on
//! `PlayerEngine::browser_tx` (same as browser mode, `OutputMode::Cast`),
//! then converted to s16le by [`f32_to_s16_le`] in the `/cast/stream` handler.
//!
//! AirPlay/RAAT (the other half of #28) is tracked in a separate issue.

use serde::{Deserialize, Serialize};

// ---------- CastV2 protobuf (cast_channel.proto, hand-rolled) ----------

pub const NS_CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
pub const NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
pub const NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
pub const NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";
/// Default Media Receiver — the app every Chromecast ships with.
pub const DEFAULT_MEDIA_RECEIVER_APP_ID: &str = "CC1AD845";
pub const CAST_PORT: u16 = 8009;
pub const SENDER_ID: &str = "sender-0";
pub const RECEIVER_ID: &str = "receiver-0";
/// Safety cap on a single framed message (8 MiB).
pub const MAX_FRAME: usize = 8 * 1024 * 1024;

/// One CastV2 channel message. `payload_utf8` = STRING payload (JSON),
/// `payload_binary` = BINARY payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastMessage {
    pub source_id: String,
    pub destination_id: String,
    pub namespace: String,
    pub payload_utf8: Option<String>,
    pub payload_binary: Option<Vec<u8>>,
}

impl CastMessage {
    /// STRING (JSON) message from the default sender to `destination_id`.
    pub fn string(namespace: &str, destination_id: &str, payload: String) -> Self {
        CastMessage {
            source_id: SENDER_ID.to_string(),
            destination_id: destination_id.to_string(),
            namespace: namespace.to_string(),
            payload_utf8: Some(payload),
            payload_binary: None,
        }
    }

    /// BINARY message from the default sender to `destination_id`.
    pub fn binary(namespace: &str, destination_id: &str, payload: Vec<u8>) -> Self {
        CastMessage {
            source_id: SENDER_ID.to_string(),
            destination_id: destination_id.to_string(),
            namespace: namespace.to_string(),
            payload_utf8: None,
            payload_binary: Some(payload),
        }
    }
}

/// Appends a protobuf varint.
pub fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

/// Appends a length-delimited field (string or bytes).
fn push_len_delimited(field: u32, data: &[u8], out: &mut Vec<u8>) {
    encode_varint((u64::from(field) << 3) | 2, out);
    encode_varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

/// Encodes one full channel frame: 4-byte big-endian length + protobuf body.
pub fn encode_message(msg: &CastMessage) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::new();
    // field 1: protocol_version = CASTV2_1_0 (0)
    encode_varint(1u64 << 3, &mut body);
    encode_varint(0, &mut body);
    push_len_delimited(2, msg.source_id.as_bytes(), &mut body);
    push_len_delimited(3, msg.destination_id.as_bytes(), &mut body);
    push_len_delimited(4, msg.namespace.as_bytes(), &mut body);
    // field 5: payload_type — STRING (0) if a utf8 payload is set, else BINARY (1)
    let binary = msg.payload_utf8.is_none();
    encode_varint(5u64 << 3, &mut body);
    encode_varint(if binary { 1 } else { 0 }, &mut body);
    if let Some(p) = &msg.payload_utf8 {
        push_len_delimited(6, p.as_bytes(), &mut body);
    }
    if let Some(p) = &msg.payload_binary {
        push_len_delimited(7, p, &mut body);
    }
    let mut frame = Vec::with_capacity(body.len() + 4);
    frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    frame.extend_from_slice(&body);
    frame
}

/// Result of [`decode_frame`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameRead {
    /// Not enough bytes yet — wait for more.
    NeedMore,
    /// Malformed frame.
    Invalid,
    /// A complete frame and its total size (4-byte prefix included).
    Frame(CastMessage, usize),
}

/// Reads one varint from `buf` at `off`; returns (value, next offset).
fn read_varint(buf: &[u8], mut off: usize) -> Option<(u64, usize)> {
    let mut v: u64 = 0;
    let mut shift = 0u32;
    loop {
        let b = *buf.get(off)?;
        off += 1;
        v |= u64::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return Some((v, off));
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
}

/// Decodes the first frame of `buf` (length prefix included in the size).
pub fn decode_frame(buf: &[u8]) -> FrameRead {
    if buf.len() < 4 {
        return FrameRead::NeedMore;
    }
    let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
    if len > MAX_FRAME {
        return FrameRead::Invalid;
    }
    if buf.len() < 4 + len {
        return FrameRead::NeedMore;
    }
    let body = &buf[4..4 + len];
    let mut off = 0usize;
    let mut source_id = String::new();
    let mut destination_id = String::new();
    let mut namespace = String::new();
    let mut payload_utf8: Option<String> = None;
    let mut payload_binary: Option<Vec<u8>> = None;
    while off < body.len() {
        let Some((tag, o)) = read_varint(body, off) else {
            return FrameRead::Invalid;
        };
        off = o;
        let field = tag >> 3;
        let wire = tag & 7;
        match wire {
            0 => {
                // varint field: protocol_version (1), payload_type (5) — skipped
                let Some((_, o2)) = read_varint(body, off) else {
                    return FrameRead::Invalid;
                };
                off = o2;
            }
            2 => {
                let Some((l, o2)) = read_varint(body, off) else {
                    return FrameRead::Invalid;
                };
                off = o2;
                let l = l as usize;
                if body.len() < off + l {
                    return FrameRead::Invalid;
                }
                let data = &body[off..off + l];
                off += l;
                match field {
                    2 => source_id = String::from_utf8_lossy(data).into_owned(),
                    3 => destination_id = String::from_utf8_lossy(data).into_owned(),
                    4 => namespace = String::from_utf8_lossy(data).into_owned(),
                    6 => payload_utf8 = Some(String::from_utf8_lossy(data).into_owned()),
                    7 => payload_binary = Some(data.to_vec()),
                    _ => {} // unknown length-delimited field: skipped
                }
            }
            5 => {
                if body.len() < off + 4 {
                    return FrameRead::Invalid;
                }
                off += 4;
            }
            1 => {
                if body.len() < off + 8 {
                    return FrameRead::Invalid;
                }
                off += 8;
            }
            _ => return FrameRead::Invalid,
        }
    }
    FrameRead::Frame(
        CastMessage {
            source_id,
            destination_id,
            namespace,
            payload_utf8,
            payload_binary,
        },
        4 + len,
    )
}

// ---------- message builders (JSON payloads) ----------

pub fn connect_msg() -> CastMessage {
    CastMessage::string(NS_CONNECTION, RECEIVER_ID, "{\"type\":\"CONNECT\"}".into())
}

pub fn ping_msg() -> CastMessage {
    CastMessage::string(NS_HEARTBEAT, RECEIVER_ID, "{\"type\":\"PING\"}".into())
}

pub fn pong_msg() -> CastMessage {
    CastMessage::string(NS_HEARTBEAT, RECEIVER_ID, "{\"type\":\"PONG\"}".into())
}

pub fn get_receiver_status_msg(request_id: u64) -> CastMessage {
    CastMessage::string(
        NS_RECEIVER,
        RECEIVER_ID,
        format!("{{\"type\":\"GET_STATUS\",\"requestId\":{request_id}}}"),
    )
}

pub fn launch_app_msg(app_id: &str, request_id: u64) -> CastMessage {
    CastMessage::string(
        NS_RECEIVER,
        RECEIVER_ID,
        format!("{{\"type\":\"LAUNCH\",\"appId\":\"{app_id}\",\"requestId\":{request_id}}}"),
    )
}

pub fn stop_app_msg(session_id: &str, request_id: u64) -> CastMessage {
    CastMessage::string(
        NS_RECEIVER,
        RECEIVER_ID,
        format!("{{\"type\":\"STOP\",\"sessionId\":\"{session_id}\",\"requestId\":{request_id}}}"),
    )
}

/// `SET_VOLUME` on the receiver namespace (`level` 0.0–1.0).
pub fn set_volume_msg(level: f64, muted: bool, request_id: u64) -> CastMessage {
    CastMessage::string(
        NS_RECEIVER,
        RECEIVER_ID,
        format!(
            "{{\"type\":\"SET_VOLUME\",\"volume\":{{\"level\":{level},\"muted\":{muted}}},\"requestId\":{request_id}}}"
        ),
    )
}

/// `LOAD` on the media namespace, sent to the launched app's transport id.
/// `stream_type` is `LIVE` for our endless PCM stream.
pub fn load_msg(
    request_id: u64,
    dest_transport_id: &str,
    url: &str,
    content_type: &str,
    title: &str,
) -> CastMessage {
    let payload = serde_json::json!({
        "type": "LOAD",
        "requestId": request_id,
        "media": {
            "contentId": url,
            "streamType": "LIVE",
            "contentType": content_type,
            "metadata": { "metadataType": 0, "title": title },
        },
        "currentTime": 0,
        "autoplay": true,
    });
    CastMessage::string(NS_MEDIA, dest_transport_id, payload.to_string())
}

/// Media command (`PLAY` / `PAUSE` / `STOP` / `SEEK`) to the app transport id.
/// `current_time` is only sent for `SEEK`.
pub fn media_cmd_msg(
    request_id: u64,
    dest_transport_id: &str,
    cmd: &str,
    media_session_id: i64,
    current_time: Option<f64>,
) -> CastMessage {
    let mut v = serde_json::json!({
        "type": cmd,
        "requestId": request_id,
        "mediaSessionId": media_session_id,
    });
    if let Some(ct) = current_time {
        v["currentTime"] = serde_json::json!(ct);
    }
    CastMessage::string(NS_MEDIA, dest_transport_id, v.to_string())
}

// ---------- payload parsers ----------

/// One application running on the receiver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppStatus {
    pub app_id: String,
    pub display_name: String,
    pub session_id: String,
    pub transport_id: String,
}

/// Parsed `RECEIVER_STATUS` payload.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ReceiverStatus {
    pub volume_level: Option<f64>,
    pub muted: bool,
    pub apps: Vec<AppStatus>,
}

/// `"type"` field of any Cast JSON payload.
pub fn parse_payload_type(payload: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(payload)
        .ok()?
        .get("type")?
        .as_str()
        .map(str::to_string)
}

/// Parses a `RECEIVER_STATUS` payload (`{"status": {"volume": …, "applications": […]}}`).
pub fn parse_receiver_status(payload: &str) -> Option<ReceiverStatus> {
    let v: serde_json::Value = serde_json::from_str(payload).ok()?;
    let status = v.get("status")?;
    let mut rs = ReceiverStatus::default();
    if let Some(vol) = status.get("volume") {
        rs.volume_level = vol.get("level").and_then(|l| l.as_f64());
        rs.muted = vol.get("muted").and_then(|m| m.as_bool()).unwrap_or(false);
    }
    if let Some(apps) = status.get("applications").and_then(|a| a.as_array()) {
        for a in apps {
            rs.apps.push(AppStatus {
                app_id: a
                    .get("appId")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                display_name: a
                    .get("displayName")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                session_id: a
                    .get("sessionId")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                transport_id: a
                    .get("transportId")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }
    Some(rs)
}

/// Finds a running app by id (e.g. [`DEFAULT_MEDIA_RECEIVER_APP_ID`]).
pub fn find_app<'a>(rs: &'a ReceiverStatus, app_id: &str) -> Option<&'a AppStatus> {
    rs.apps.iter().find(|a| a.app_id == app_id)
}

/// Parsed `MEDIA_STATUS` payload (first entry of `status`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MediaStatusInfo {
    pub request_id: Option<u64>,
    pub media_session_id: Option<i64>,
    pub player_state: Option<String>,
    pub current_time: Option<f64>,
}

/// Parses a `MEDIA_STATUS` broadcast payload.
pub fn parse_media_status(payload: &str) -> Option<MediaStatusInfo> {
    let v: serde_json::Value = serde_json::from_str(payload).ok()?;
    let arr = v.get("status")?.as_array()?;
    let first = arr.first();
    Some(MediaStatusInfo {
        request_id: v.get("requestId").and_then(|r| r.as_u64()),
        media_session_id: first
            .and_then(|f| f.get("mediaSessionId"))
            .and_then(|m| m.as_i64()),
        player_state: first
            .and_then(|f| f.get("playerState"))
            .and_then(|p| p.as_str())
            .map(str::to_string),
        current_time: first
            .and_then(|f| f.get("currentTime"))
            .and_then(|c| c.as_f64()),
    })
}

// ---------- stream format helpers ----------

/// Content type of the live PCM stream served by `/cast/stream`.
pub fn l16_content_type(rate: u32, channels: u16) -> String {
    format!("audio/L16; rate={rate}; channels={channels}")
}

/// URL of the live stream on this server (`base_url` = `http://<ip>:<port>`).
pub fn stream_url(base_url: &str) -> String {
    format!("{}/cast/stream", base_url.trim_end_matches('/'))
}

/// f32 PCM (post-gain) -> interleaved s16le bytes, with clamping.
pub fn f32_to_s16_le(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let v = if clamped >= 0.0 {
            (clamped * 32767.0).round() as i32
        } else {
            (clamped * 32768.0).round() as i32
        };
        out.extend_from_slice(&(v as i16).to_le_bytes());
    }
    out
}

// ---------- mDNS (hand-rolled DNS codec) ----------

pub const MDNS_GROUP: std::net::IpAddr =
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(224, 0, 0, 251));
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
            if next.is_none() {
                next = Some(o + 2);
            }
            jumps += 1;
            if jumps > 16 {
                return None; // pointer loop
            }
            o = ptr;
        } else if b == 0 {
            if next.is_none() {
                next = Some(o + 1);
            }
            let mut name = labels.join(".");
            if !name.is_empty() {
                name.push('.');
            }
            return Some((name, next.unwrap()));
        } else {
            let l = b as usize;
            let label = buf.get(o + 1..o + 1 + l)?;
            labels.push(String::from_utf8_lossy(label).into_owned());
            o += 1 + l;
        }
    }
}

/// Parses a full DNS message (header + questions + answers), following
/// name compression pointers (0xC0). `None` if malformed.
pub fn parse_dns_message(bytes: &[u8]) -> Option<Vec<DnsRecord>> {
    if bytes.len() < 12 {
        return None;
    }
    let qd = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
    let an = u16::from_be_bytes([bytes[6], bytes[7]]) as usize;
    let ns = u16::from_be_bytes([bytes[8], bytes[9]]) as usize;
    let ar = u16::from_be_bytes([bytes[10], bytes[11]]) as usize;
    let mut off = 12usize;
    // skip questions
    for _ in 0..qd {
        let (_, o) = read_name(bytes, off)?;
        off = o + 4; // qtype + qclass
        if bytes.len() < off {
            return None;
        }
    }
    let mut recs = Vec::new();
    for _ in 0..(an + ns + ar) {
        let (name, o) = read_name(bytes, off)?;
        off = o;
        if bytes.len() < off + 10 {
            return None;
        }
        let rtype = u16::from_be_bytes([bytes[off], bytes[off + 1]]);
        let rdlen = u16::from_be_bytes([bytes[off + 8], bytes[off + 9]]) as usize;
        off += 10;
        if bytes.len() < off + rdlen {
            return None;
        }
        let rdata = &bytes[off..off + rdlen];
        off += rdlen;
        let rec = match rtype {
            12 => {
                let (target, _) = read_name(bytes, off - rdlen)?;
                DnsRecord::Ptr { name, target }
            }
            33 => {
                if rdlen < 6 {
                    return None;
                }
                let port = u16::from_be_bytes([rdata[4], rdata[5]]);
                let (target, _) = read_name(bytes, off - rdlen + 6)?;
                DnsRecord::Srv { name, port, target }
            }
            16 => {
                let mut items = Vec::new();
                let mut i = 0usize;
                while i < rdata.len() {
                    let l = rdata[i] as usize;
                    i += 1;
                    if rdata.len() < i + l {
                        return None;
                    }
                    items.push(String::from_utf8_lossy(&rdata[i..i + l]).into_owned());
                    i += l;
                }
                DnsRecord::Txt { name, items }
            }
            1 => {
                if rdlen != 4 {
                    DnsRecord::Other { name, rtype }
                } else {
                    DnsRecord::A {
                        name,
                        addr: [rdata[0], rdata[1], rdata[2], rdata[3]],
                    }
                }
            }
            other => DnsRecord::Other { name, rtype: other },
        };
        recs.push(rec);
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

/// Correlates PTR/SRV/TXT/A records into Cast devices
/// (only instances of [`GOOGLECAST_SERVICE`]).
pub fn devices_from_records(recs: &[DnsRecord]) -> Vec<CastDevice> {
    let mut instances: Vec<String> = Vec::new();
    let mut srv: std::collections::HashMap<String, (u16, String)> =
        std::collections::HashMap::new();
    let mut txt: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    let mut a: std::collections::HashMap<String, [u8; 4]> = std::collections::HashMap::new();
    for r in recs {
        match r {
            DnsRecord::Ptr { name, target } => {
                if name
                    .trim_end_matches('.')
                    .eq_ignore_ascii_case(GOOGLECAST_SERVICE.trim_end_matches('.'))
                    && !instances.contains(target)
                {
                    instances.push(target.clone());
                }
            }
            DnsRecord::Srv { name, port, target } => {
                srv.insert(
                    name.trim_end_matches('.').to_ascii_lowercase(),
                    (*port, target.clone()),
                );
            }
            DnsRecord::Txt { name, items } => {
                txt.insert(
                    name.trim_end_matches('.').to_ascii_lowercase(),
                    items.clone(),
                );
            }
            DnsRecord::A { name, addr } => {
                a.insert(name.trim_end_matches('.').to_ascii_lowercase(), *addr);
            }
            DnsRecord::Other { .. } => {}
        }
    }
    let mut out = Vec::new();
    for inst in instances {
        let Some((port, target)) = srv.get(&inst.trim_end_matches('.').to_ascii_lowercase()) else {
            continue; // no SRV -> no channel endpoint
        };
        let items = txt
            .get(&inst.trim_end_matches('.').to_ascii_lowercase())
            .cloned()
            .unwrap_or_default();
        let host = {
            let key = target.trim_end_matches('.').to_ascii_lowercase();
            match a.get(&key) {
                Some(ip) => std::net::Ipv4Addr::from(*ip).to_string(),
                None => target.trim_end_matches('.').to_string(),
            }
        };
        let name = txt_get(&items, "fn")
            .map(str::to_string)
            .unwrap_or_else(|| inst.split('.').next().unwrap_or(&inst).to_string());
        out.push(CastDevice {
            id: txt_get(&items, "id")
                .map(str::to_string)
                .unwrap_or_else(|| inst.clone()),
            name,
            host,
            port: *port,
            model: txt_get(&items, "md").unwrap_or("").to_string(),
            txt: items,
        });
    }
    out
}

// ---------- CastV2 session: framing IO, reader/writer pump, TLS link ----------

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header;
use axum::response::Response;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use auris_core::{BrowserFrame, OutputMode, PlayerState};

use crate::{ApiResult, AppState};

fn err(msg: impl Into<String>) -> crate::ApiError {
    crate::ApiError(auris_core::AurisError::other(msg.into()))
}

/// Writes one framed CastMessage.
pub async fn write_frame<IO: AsyncWrite + Unpin>(
    io: &mut IO,
    msg: &CastMessage,
) -> std::io::Result<()> {
    io.write_all(&encode_message(msg)).await?;
    io.flush().await
}

/// Reads one framed CastMessage, buffering partial frames in `buf`.
/// `Err` on EOF or malformed frame.
pub async fn read_frame<IO: AsyncRead + Unpin>(
    io: &mut IO,
    buf: &mut Vec<u8>,
) -> std::io::Result<CastMessage> {
    loop {
        match decode_frame(buf) {
            FrameRead::Frame(m, n) => {
                buf.drain(..n);
                return Ok(m);
            }
            FrameRead::Invalid => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "frame CastV2 malformee",
                ));
            }
            FrameRead::NeedMore => {
                let mut tmp = [0u8; 8192];
                let n = io.read(&mut tmp).await?;
                if n == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "canal CastV2 ferme",
                    ));
                }
                buf.extend_from_slice(&tmp[..n]);
            }
        }
    }
}

/// Shared state of one Cast connection, fed by the reader task.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ConnState {
    /// False once the reader task saw EOF/error (connection dead).
    pub open: bool,
    pub receiver: Option<ReceiverStatus>,
    pub media: Option<MediaStatusInfo>,
}

/// Applies one incoming message to `state`; returns an optional immediate
/// reply (PONG to a heartbeat PING).
pub fn handle_incoming(msg: &CastMessage, state: &Arc<RwLock<ConnState>>) -> Option<CastMessage> {
    match msg.namespace.as_str() {
        NS_RECEIVER => {
            if let Some(p) = &msg.payload_utf8
                && let Some(rs) = parse_receiver_status(p)
            {
                state.write().unwrap().receiver = Some(rs);
            }
        }
        NS_MEDIA => {
            if let Some(p) = &msg.payload_utf8
                && let Some(ms) = parse_media_status(p)
            {
                state.write().unwrap().media = Some(ms);
            }
        }
        NS_HEARTBEAT if msg.payload_utf8.as_deref() == Some("{\"type\":\"PING\"}") => {
            return Some(pong_msg());
        }
        _ => {}
    }
    None
}

/// Splits `io` and spawns the reader/writer pump of a Cast session.
/// Outgoing messages come from `rx`; incoming frames update `state`.
/// Both tasks end when the channel closes or the socket dies.
pub fn spawn_session<IO: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    io: IO,
    state: Arc<RwLock<ConnState>>,
    rx: tokio::sync::mpsc::Receiver<CastMessage>,
) {
    let (mut rd, wr) = tokio::io::split(io);
    let wr = Arc::new(tokio::sync::Mutex::new(wr));
    let (done_tx, mut done_rx) = tokio::sync::watch::channel(false);
    // writer task: ends when the channel closes or the socket dies
    {
        let wr = wr.clone();
        let done_tx = done_tx.clone();
        let mut rx = rx;
        let mut done_rx = done_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    msg = rx.recv() => {
                        match msg {
                            Some(msg) => {
                                let mut g = wr.lock().await;
                                if write_frame(&mut *g, &msg).await.is_err() { break; }
                            }
                            None => break,
                        }
                    }
                    _ = done_rx.changed() => {
                        if *done_rx.borrow() { break; }
                    }
                }
            }
            let _ = done_tx.send(true);
        });
    }
    // reader task: ends on EOF/error or when the writer stopped
    {
        let st = state.clone();
        let done_tx = done_tx.clone();
        tokio::spawn(async move {
            let mut buf: Vec<u8> = Vec::new();
            loop {
                tokio::select! {
                    res = read_frame(&mut rd, &mut buf) => {
                        match res {
                            Ok(msg) => {
                                if let Some(reply) = handle_incoming(&msg, &st) {
                                    let mut g = wr.lock().await;
                                    if write_frame(&mut *g, &reply).await.is_err() { break; }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    _ = done_rx.changed() => {
                        if *done_rx.borrow() { break; }
                    }
                }
            }
            st.write().unwrap().open = false;
            let _ = done_tx.send(true);
        });
    }
}

/// A live Cast channel: outgoing messages go through an mpsc to the writer task.
pub trait CastLink: Send + Sync {
    fn device(&self) -> &CastDevice;
    fn state(&self) -> &Arc<RwLock<ConnState>>;
    fn send(
        &self,
        msg: CastMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>>;
}

/// Channel-backed link (the real one wraps a TLS stream via [`spawn_session`]).
pub struct ChannelLink {
    device: CastDevice,
    tx: tokio::sync::mpsc::Sender<CastMessage>,
    state: Arc<RwLock<ConnState>>,
}

impl CastLink for ChannelLink {
    fn device(&self) -> &CastDevice {
        &self.device
    }
    fn state(&self) -> &Arc<RwLock<ConnState>> {
        &self.state
    }
    fn send(
        &self,
        msg: CastMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move {
            self.tx
                .send(msg)
                .await
                .map_err(|e| format!("lien cast ferme: {e}"))
        })
    }
}

/// Connects a device (TLS) and returns its link. Injectable for tests.
pub type Connector = Arc<
    dyn Fn(
            CastDevice,
            Arc<RwLock<ConnState>>,
        ) -> Pin<Box<dyn Future<Output = Result<Arc<dyn CastLink>, String>> + Send>>
        + Send
        + Sync,
>;

/// Cast device certificates are self-signed (no PKI on the LAN): the channel
/// is authenticated by the mDNS discovery + the LAN itself, like every
/// open-source Cast client.
#[derive(Debug)]
struct NoCertVerify;

impl rustls::client::danger::ServerCertVerifier for NoCertVerify {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        use rustls::SignatureScheme::*;
        vec![
            ECDSA_NISTP256_SHA256,
            ECDSA_NISTP384_SHA384,
            ED25519,
            RSA_PKCS1_SHA256,
            RSA_PKCS1_SHA384,
            RSA_PKCS1_SHA512,
            RSA_PSS_SHA256,
            RSA_PSS_SHA384,
            RSA_PSS_SHA512,
        ]
    }
}

/// rustls client config accepting the device's self-signed certificate.
pub fn tls_client_config() -> Arc<rustls::ClientConfig> {
    Arc::new(
        rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("versions TLS par defaut")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(NoCertVerify))
        .with_no_client_auth(),
    )
}

/// Default connector: TCP + TLS to `<host>:<port>` (8009), then the session pump.
pub fn default_connector() -> Connector {
    Arc::new(|dev, state| {
        Box::pin(async move {
            let server_name = rustls::pki_types::ServerName::try_from(dev.host.clone())
                .map_err(|e| format!("server name '{}': {e}", dev.host))?;
            let stream = tokio::net::TcpStream::connect((dev.host.as_str(), dev.port))
                .await
                .map_err(|e| format!("TCP {}:{}: {e}", dev.host, dev.port))?;
            let tls = tokio_rustls::TlsConnector::from(tls_client_config())
                .connect(server_name, stream)
                .await
                .map_err(|e| format!("TLS vers {}: {e}", dev.host))?;
            let (tx, rx) = tokio::sync::mpsc::channel::<CastMessage>(64);
            spawn_session(tls, state.clone(), rx);
            let link: Arc<dyn CastLink> = Arc::new(ChannelLink {
                device: dev,
                tx,
                state,
            });
            link.send(connect_msg()).await?;
            Ok(link)
        })
    })
}

/// In-memory connector for tests: records every sent message and presets the
/// connection state (as if the receiver had answered).
pub fn mock_connector(sent: Arc<Mutex<Vec<CastMessage>>>, preset: ConnState) -> Connector {
    Arc::new(move |dev, state| {
        let sent = sent.clone();
        let preset = preset.clone();
        Box::pin(async move {
            *state.write().unwrap() = preset;
            let (tx, mut rx) = tokio::sync::mpsc::channel::<CastMessage>(64);
            tokio::spawn(async move {
                while let Some(m) = rx.recv().await {
                    sent.lock().unwrap().push(m);
                }
            });
            let link: Arc<dyn CastLink> = Arc::new(ChannelLink {
                device: dev,
                tx,
                state,
            });
            Ok(link)
        })
    })
}

// ---------- hub ----------

#[derive(Default)]
struct HubInner {
    devices: Vec<CastDevice>,
    scanning: bool,
    link: Option<Arc<dyn CastLink>>,
}

/// One active cast session, exposed to the UI.
#[derive(Debug, Clone, Serialize)]
pub struct ActiveCast {
    pub device: CastDevice,
    pub state: ConnState,
}

/// Status payload of `GET /api/cast/devices`.
#[derive(Debug, Clone, Serialize)]
pub struct CastStatus {
    /// mDNS discovery + /api/cast/* enabled in settings (cast.enabled).
    pub available: bool,
    pub scanning: bool,
    pub devices: Vec<CastDevice>,
    pub active: Option<ActiveCast>,
    pub log: Vec<String>,
    pub error: Option<String>,
}

/// Chromecast hub (#28): mDNS discovery + CastV2 sessions + output selection.
pub struct CastHub {
    inner: Mutex<HubInner>,
    engine: Arc<auris_player::PlayerEngine>,
    request_id: AtomicU64,
    connector: Connector,
    log: Mutex<Vec<String>>,
}

impl CastHub {
    pub fn new(engine: Arc<auris_player::PlayerEngine>) -> Self {
        Self::with_connector(engine, default_connector())
    }

    pub fn with_connector(engine: Arc<auris_player::PlayerEngine>, connector: Connector) -> Self {
        CastHub {
            inner: Mutex::new(HubInner::default()),
            engine,
            request_id: AtomicU64::new(1),
            connector,
            log: Mutex::new(Vec::new()),
        }
    }

    pub fn next_request_id(&self) -> u64 {
        self.request_id.fetch_add(1, Ordering::Relaxed)
    }

    fn log_line(&self, line: String) {
        let mut l = self.log.lock().unwrap();
        l.push(line);
        if l.len() > 100 {
            let drop = l.len() - 100;
            l.drain(..drop);
        }
    }

    /// Inserts or replaces a device (manual add by IP, or mDNS result).
    pub fn upsert_device(&self, d: CastDevice) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(slot) = inner.devices.iter_mut().find(|x| x.id == d.id) {
            *slot = d;
        } else {
            inner.devices.push(d);
        }
    }

    pub fn devices(&self) -> Vec<CastDevice> {
        self.inner.lock().unwrap().devices.clone()
    }

    pub fn active(&self) -> Option<Arc<dyn CastLink>> {
        self.inner.lock().unwrap().link.clone()
    }

    pub fn status(&self, available: bool, error: Option<String>) -> CastStatus {
        let inner = self.inner.lock().unwrap();
        CastStatus {
            available,
            scanning: inner.scanning,
            devices: inner.devices.clone(),
            active: inner.link.as_ref().map(|l| ActiveCast {
                device: l.device().clone(),
                state: l.state().read().unwrap().clone(),
            }),
            log: self.log.lock().unwrap().clone(),
            error,
        }
    }

    /// `GET /api/cast/devices`: refresh the list (mDNS answers may have
    /// arrived since the last scan).
    pub async fn refresh(&self, available: bool) -> CastStatus {
        self.status(available, None)
    }

    /// One active mDNS query (QU, from an ephemeral port — works even when
    /// another daemon holds 5353). Answers are unicast back to us.
    pub async fn scan_once(&self, available: bool) -> CastStatus {
        {
            self.inner.lock().unwrap().scanning = true;
        }
        let res = self.mdns_query().await;
        let mut inner = self.inner.lock().unwrap();
        inner.scanning = false;
        match res {
            Ok(devs) => {
                for d in devs {
                    // keep the map small and the ids stable
                    if let Some(slot) = inner.devices.iter_mut().find(|x| x.id == d.id) {
                        *slot = d;
                    } else {
                        inner.devices.push(d);
                    }
                }
                drop(inner);
                self.status(available, None)
            }
            Err(e) => {
                self.log_line(format!("mDNS: {e}"));
                self.status(available, Some(e))
            }
        }
    }

    async fn mdns_query(&self) -> Result<Vec<CastDevice>, String> {
        let sock = tokio::net::UdpSocket::bind("0.0.0.0:0")
            .await
            .map_err(|e| format!("bind UDP: {e}"))?;
        let query = build_mdns_query(GOOGLECAST_SERVICE);
        for _ in 0..3 {
            let _ = sock.send_to(&query, (MDNS_GROUP, MDNS_PORT)).await;
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        let mut buf = [0u8; 9000];
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        let mut found: Vec<CastDevice> = Vec::new();
        loop {
            match tokio::time::timeout_at(deadline, sock.recv_from(&mut buf)).await {
                Ok(Ok((n, _src))) => {
                    if let Some(recs) = parse_dns_message(&buf[..n]) {
                        for d in devices_from_records(&recs) {
                            if !found.iter().any(|x| x.id == d.id) {
                                found.push(d);
                            }
                        }
                    }
                }
                Ok(Err(e)) => return Err(format!("recv UDP: {e}")),
                Err(_) => break, // timeout: collect what we got
            }
        }
        Ok(found)
    }

    /// Periodic discovery loop (spawned by `serve`), gated on cast.enabled.
    pub async fn discovery_loop(self: Arc<Self>, settings: Arc<RwLock<auris_core::Settings>>) {
        loop {
            if settings.read().unwrap().cast.enabled {
                let available = true;
                let _ = self.scan_once(available).await;
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    }

    /// Connects (or reuses) the session for device `id` and asks for the
    /// receiver status.
    pub async fn connect(&self, id: &str) -> Result<Arc<dyn CastLink>, String> {
        {
            let inner = self.inner.lock().unwrap();
            if let Some(l) = &inner.link
                && l.device().id == id
            {
                return Ok(l.clone());
            }
        }
        let dev = self
            .inner
            .lock()
            .unwrap()
            .devices
            .iter()
            .find(|d| d.id == id)
            .cloned()
            .ok_or_else(|| format!("appareil Cast inconnu: {id}"))?;
        let state = Arc::new(RwLock::new(ConnState {
            open: true,
            ..Default::default()
        }));
        let link = (self.connector)(dev, state).await?;
        let rid = self.next_request_id();
        let _ = link.send(get_receiver_status_msg(rid)).await;
        self.inner.lock().unwrap().link = Some(link.clone());
        Ok(link)
    }

    pub async fn disconnect(&self) {
        let link = self.inner.lock().unwrap().link.take();
        if let Some(l) = link {
            let _ = l
                .send(CastMessage::string(
                    NS_CONNECTION,
                    RECEIVER_ID,
                    "{\"type\":\"CLOSE\"}".into(),
                ))
                .await;
            // dropping the link closes the mpsc -> writer task ends -> TLS closes
        }
    }

    /// Polls `state` until `pred` holds or `timeout` expires.
    pub async fn wait_for(
        state: &Arc<RwLock<ConnState>>,
        pred: impl Fn(&ConnState) -> bool,
        timeout: Duration,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if pred(&state.read().unwrap()) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// `http://<lan-ip>:<bound-port>` — base URL announced to the Cast device.
    pub fn base_url(&self, s: &AppState) -> String {
        let port = s
            .bound_addr
            .read()
            .unwrap()
            .map(|a| a.port())
            .unwrap_or(3000);
        format!("http://{}:{}", crate::dlna_renderer::local_ip(), port)
    }

    fn app_transport(state: &Arc<RwLock<ConnState>>) -> Option<String> {
        state
            .read()
            .unwrap()
            .receiver
            .as_ref()
            .and_then(|r| find_app(r, DEFAULT_MEDIA_RECEIVER_APP_ID))
            .map(|a| a.transport_id.clone())
    }

    /// Selects the Cast device `id` as the audio output: connects, launches
    /// the Default Media Receiver if needed, switches the engine to cast mode
    /// and LOADs the live PCM stream. Persists `cast:<name>` + mode Cast.
    pub async fn set_output(&self, s: &AppState, id: &str) -> ApiResult<PlayerState> {
        let dev = self
            .devices()
            .into_iter()
            .find(|d| d.id == id || d.name == id)
            .ok_or_else(|| {
                err(format!(
                    "appareil Cast introuvable: {id} (lancer un scan ?) — connus: {}",
                    self.devices()
                        .iter()
                        .map(|d| d.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })?;
        let link = self.connect(&dev.id).await.map_err(err)?;
        let state = link.state().clone();
        // wait for the first RECEIVER_STATUS
        Self::wait_for(&state, |st| st.receiver.is_some(), Duration::from_secs(5)).await;
        // launch the Default Media Receiver if it is not running yet
        if Self::app_transport(&state).is_none() {
            let rid = self.next_request_id();
            link.send(launch_app_msg(DEFAULT_MEDIA_RECEIVER_APP_ID, rid))
                .await
                .map_err(err)?;
            Self::wait_for(
                &state,
                |st| Self::app_transport_state(st).is_some(),
                Duration::from_secs(8),
            )
            .await;
        }
        let transport = Self::app_transport(&state).ok_or_else(|| {
            err(format!(
                "le Default Media Receiver ne repond pas sur « {} »",
                dev.name
            ))
        })?;
        // switch the engine to cast output (DAC muted, PCM -> /cast/stream)
        s.engine.set_cast_output(Some(dev.name.clone()));
        let (rate, channels) = s.engine.browser_spec().unwrap_or((44100, 2));
        let base = self.base_url(s);
        let url = stream_url(&base);
        let ct = l16_content_type(rate, channels);
        let rid = self.next_request_id();
        link.send(load_msg(rid, &transport, &url, &ct, "Auris"))
            .await
            .map_err(err)?;
        Self::wait_for(
            &state,
            |st| st.media.as_ref().and_then(|m| m.media_session_id).is_some(),
            Duration::from_secs(8),
        )
        .await;
        self.log_line(format!("LOAD vers « {} » ({url}, {ct})", dev.name));
        // watchers: re-LOAD on format change, forward play/pause/stop
        self.spawn_reload_watcher(link.clone(), base, (rate, channels));
        self.spawn_control_forwarder(link.clone());
        s.persist_player(Some(format!("cast:{}", dev.name)), OutputMode::Cast);
        Ok(s.engine.state())
    }

    fn app_transport_state(st: &ConnState) -> Option<String> {
        st.receiver
            .as_ref()
            .and_then(|r| find_app(r, DEFAULT_MEDIA_RECEIVER_APP_ID))
            .map(|a| a.transport_id.clone())
    }

    /// Re-LOADs the stream when the engine's PCM format changes (new track
    /// at another rate): the receiver re-fetches the same URL with the new
    /// content type.
    fn spawn_reload_watcher(&self, link: Arc<dyn CastLink>, base: String, initial: (u32, u16)) {
        let state = link.state().clone();
        let rid = Arc::new(AtomicU64::new(1));
        let mut rx = self.engine.browser_tx.subscribe();
        tokio::spawn(async move {
            let mut loaded = initial;
            loop {
                match rx.recv().await {
                    Ok(BrowserFrame::Spec { rate, channels }) => {
                        if (rate, channels) != loaded {
                            loaded = (rate, channels);
                            let transport = Self::app_transport_state(&state.read().unwrap());
                            if let Some(t) = transport {
                                let id = rid.fetch_add(1, Ordering::Relaxed);
                                let _ = link
                                    .send(load_msg(
                                        id,
                                        &t,
                                        &stream_url(&base),
                                        &l16_content_type(rate, channels),
                                        "Auris",
                                    ))
                                    .await;
                            }
                        }
                    }
                    Ok(BrowserFrame::Pcm(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    /// Forwards play/pause/stop to the Cast media session while casting.
    fn spawn_control_forwarder(&self, link: Arc<dyn CastLink>) {
        let state = link.state().clone();
        let rid = Arc::new(AtomicU64::new(1_000_000));
        let mut ev = self.engine.events.subscribe();
        tokio::spawn(async move {
            loop {
                match ev.recv().await {
                    Ok(ev) if ev.kind == "state" => {
                        let Ok(st) = serde_json::from_value::<PlayerState>(ev.payload.clone())
                        else {
                            continue;
                        };
                        if st.output_mode != OutputMode::Cast {
                            continue;
                        }
                        let (Some(media), Some(transport)) = (
                            state.read().unwrap().media.clone(),
                            Self::app_transport_state(&state.read().unwrap()),
                        ) else {
                            continue;
                        };
                        let Some(sid) = media.media_session_id else {
                            continue;
                        };
                        let cmd = match st.status {
                            auris_core::PlayStatus::Playing => "PLAY",
                            auris_core::PlayStatus::Paused => "PAUSE",
                            auris_core::PlayStatus::Stopped => "STOP",
                        };
                        let id = rid.fetch_add(1, Ordering::Relaxed);
                        let _ = link
                            .send(media_cmd_msg(id, &transport, cmd, sid, None))
                            .await;
                    }
                    Ok(_) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    /// Stops casting: STOP on the media session, close the channel, back to
    /// the local default DAC.
    pub async fn stop_output(&self, s: &AppState) -> ApiResult<PlayerState> {
        if let Some(link) = self.active() {
            let state = link.state().clone();
            // RwLockReadGuard is not Send: extract owned values, drop the
            // guard before awaiting.
            let stop = {
                let rd = state.read().unwrap();
                match (rd.media.clone(), Self::app_transport_state(&rd)) {
                    (Some(media), Some(transport)) => {
                        media.media_session_id.map(|sid| (transport, sid))
                    }
                    _ => None,
                }
            };
            if let Some((transport, sid)) = stop {
                let rid = self.next_request_id();
                let _ = link
                    .send(media_cmd_msg(rid, &transport, "STOP", sid, None))
                    .await;
            }
        }
        self.disconnect().await;
        // set_output_mode writes state.output_mode synchronously (the command
        // queue only flips the out_mode atomic), so the response is already
        // "local"; SelectDevice(None) re-adopts the default DAC asynchronously.
        s.engine.set_output_mode(OutputMode::Local);
        s.engine.select_device(None);
        s.persist_player(None, OutputMode::Local);
        Ok(s.engine.state())
    }
}

// ---------- HTTP handlers ----------

#[derive(Deserialize)]
pub struct ScanBody {
    #[serde(default)]
    pub on: bool,
}

#[derive(Deserialize)]
pub struct IdBody {
    pub id: String,
}

#[derive(Deserialize)]
pub struct AddBody {
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub name: Option<String>,
}

fn cast_enabled(s: &AppState) -> bool {
    s.settings.read().unwrap().cast.enabled
}

pub async fn get_devices(State(s): State<AppState>) -> Json<CastStatus> {
    Json(s.cast.refresh(cast_enabled(&s)).await)
}

pub async fn post_scan(
    State(s): State<AppState>,
    Json(_b): Json<ScanBody>,
) -> ApiResult<Json<CastStatus>> {
    if !cast_enabled(&s) {
        return Ok(Json(
            s.cast
                .status(false, Some("cast désactivé dans les réglages".into())),
        ));
    }
    Ok(Json(s.cast.scan_once(true).await))
}

/// Parses a manual address (`192.168.1.50`, `192.168.1.50:8009`,
/// `http://tv.local:8009/`) into (host, port). `default_port` when absent.
pub fn parse_host_port(input: &str, default_port: u16) -> Option<(String, u16)> {
    let mut s = input.trim();
    if let Some(rest) = s.split("://").nth(1) {
        s = rest;
    }
    let s = s.trim_end_matches('/');
    let (host, port) = match s.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (s, default_port),
    };
    let host = host.trim().trim_matches(['[', ']']).to_string();
    if host.is_empty() || host.len() > 253 {
        return None;
    }
    Some((host, port))
}

/// Manual add (mDNS blocked by the router, fixed IP…): `id = manual:<host>:<port>`.
pub async fn post_add(
    State(s): State<AppState>,
    Json(b): Json<AddBody>,
) -> ApiResult<Json<CastStatus>> {
    let (host, port) = parse_host_port(&b.host, b.port.unwrap_or(CAST_PORT))
        .ok_or_else(|| err(format!("adresse invalide: '{}'", b.host)))?;
    let name = b.name.clone().unwrap_or_else(|| host.clone());
    s.cast.upsert_device(CastDevice {
        id: format!("manual:{host}:{port}"),
        name,
        host,
        port,
        model: String::new(),
        txt: Vec::new(),
    });
    Ok(Json(s.cast.refresh(cast_enabled(&s)).await))
}

pub async fn post_connect(
    State(s): State<AppState>,
    Json(b): Json<IdBody>,
) -> ApiResult<Json<CastStatus>> {
    s.cast.connect(&b.id).await.map_err(err)?;
    Ok(Json(s.cast.refresh(cast_enabled(&s)).await))
}

pub async fn post_disconnect(State(s): State<AppState>) -> ApiResult<Json<CastStatus>> {
    s.cast.disconnect().await;
    Ok(Json(s.cast.refresh(cast_enabled(&s)).await))
}

pub async fn post_output(
    State(s): State<AppState>,
    Json(b): Json<IdBody>,
) -> ApiResult<Json<PlayerState>> {
    Ok(Json(s.cast.set_output(&s, &b.id).await?))
}

pub async fn post_stop(State(s): State<AppState>) -> ApiResult<Json<PlayerState>> {
    Ok(Json(s.cast.stop_output(&s).await?))
}

/// Live PCM stream fetched by the Cast receiver (public route like the DLNA
/// speaker — the receiver sends no credentials). f32 post-gain -> s16le,
/// chunked transfer encoding.
pub async fn get_stream(State(s): State<AppState>) -> Response {
    let (rate, channels) = s.engine.browser_spec().unwrap_or((44100, 2));
    let ct = l16_content_type(rate, channels);
    let rx = s.engine.browser_tx.subscribe();
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(BrowserFrame::Pcm(samples)) => {
                    return Some((
                        Ok::<Bytes, std::convert::Infallible>(Bytes::from(f32_to_s16_le(&samples))),
                        rx,
                    ));
                }
                // format change: the reload watcher re-LOADs with the new content type
                Ok(BrowserFrame::Spec { .. }) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Response::builder()
        .header(header::CONTENT_TYPE, ct)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

// ---------- tests (TDD) ----------

#[cfg(test)]
mod tests {
    use super::*;

    // ----- protobuf -----

    #[test]
    fn varint_encode_28() {
        let mut out = Vec::new();
        encode_varint(0, &mut out);
        assert_eq!(out, vec![0x00]);
        out.clear();
        encode_varint(1, &mut out);
        assert_eq!(out, vec![0x01]);
        out.clear();
        encode_varint(127, &mut out);
        assert_eq!(out, vec![0x7F]);
        out.clear();
        encode_varint(128, &mut out);
        assert_eq!(out, vec![0x80, 0x01]);
        out.clear();
        encode_varint(300, &mut out);
        assert_eq!(out, vec![0xAC, 0x02]);
        out.clear();
        encode_varint(0xFFFF_FFFF, &mut out);
        assert_eq!(out, vec![0xFF, 0xFF, 0xFF, 0xFF, 0x0F]);
    }

    #[test]
    fn message_roundtrip_string_28() {
        let msg = CastMessage::string(NS_RECEIVER, RECEIVER_ID, "{\"type\":\"GET_STATUS\"}".into());
        let frame = encode_message(&msg);
        // 4-byte BE length prefix
        let len = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
        assert_eq!(len, frame.len() - 4);
        match decode_frame(&frame) {
            FrameRead::Frame(m, n) => {
                assert_eq!(n, frame.len());
                assert_eq!(m, msg);
            }
            other => panic!("attendu Frame, reçu {other:?}"),
        }
    }

    #[test]
    fn message_roundtrip_binary_28() {
        let msg = CastMessage::binary(NS_CONNECTION, RECEIVER_ID, vec![1, 2, 3, 250]);
        let frame = encode_message(&msg);
        match decode_frame(&frame) {
            FrameRead::Frame(m, n) => {
                assert_eq!(n, frame.len());
                assert_eq!(m.payload_binary.as_deref(), Some(&[1, 2, 3, 250][..]));
                assert_eq!(m.payload_utf8, None);
            }
            other => panic!("attendu Frame, reçu {other:?}"),
        }
    }

    #[test]
    fn decode_frame_truncated_28() {
        let msg = connect_msg();
        let frame = encode_message(&msg);
        assert_eq!(decode_frame(&[]), FrameRead::NeedMore);
        assert_eq!(decode_frame(&frame[..2]), FrameRead::NeedMore);
        assert_eq!(decode_frame(&frame[..frame.len() - 1]), FrameRead::NeedMore);
        // absurd length -> Invalid
        let mut bad = vec![0xFF, 0xFF, 0xFF, 0xFF];
        bad.extend_from_slice(&frame[4..]);
        assert_eq!(decode_frame(&bad), FrameRead::Invalid);
    }

    #[test]
    fn decode_two_frames_back_to_back_28() {
        let a = encode_message(&ping_msg());
        let b = encode_message(&pong_msg());
        let mut buf = a.clone();
        buf.extend_from_slice(&b);
        match decode_frame(&buf) {
            FrameRead::Frame(m, n) => {
                assert_eq!(n, a.len());
                assert_eq!(m.namespace, NS_HEARTBEAT);
                assert_eq!(m.payload_utf8.as_deref(), Some("{\"type\":\"PING\"}"));
            }
            other => panic!("{other:?}"),
        }
        match decode_frame(&buf[a.len()..]) {
            FrameRead::Frame(m, n) => {
                assert_eq!(n, b.len());
                assert_eq!(m.payload_utf8.as_deref(), Some("{\"type\":\"PONG\"}"));
            }
            other => panic!("{other:?}"),
        }
    }

    // ----- builders -----

    #[test]
    fn connect_msg_fields_28() {
        let m = connect_msg();
        assert_eq!(m.namespace, NS_CONNECTION);
        assert_eq!(m.destination_id, RECEIVER_ID);
        assert_eq!(m.source_id, SENDER_ID);
        assert_eq!(m.payload_utf8.as_deref(), Some("{\"type\":\"CONNECT\"}"));
        // and it survives a wire roundtrip
        let frame = encode_message(&m);
        match decode_frame(&frame) {
            FrameRead::Frame(m2, _) => assert_eq!(m2, m),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn load_msg_payload_28() {
        let m = load_msg(
            42,
            "web-3",
            "http://192.168.1.10:9095/cast/stream",
            "audio/L16; rate=44100; channels=2",
            "Auris",
        );
        assert_eq!(m.namespace, NS_MEDIA);
        assert_eq!(m.destination_id, "web-3");
        let p: serde_json::Value = serde_json::from_str(m.payload_utf8.as_ref().unwrap()).unwrap();
        assert_eq!(p["type"], "LOAD");
        assert_eq!(p["requestId"], 42);
        assert_eq!(
            p["media"]["contentId"],
            "http://192.168.1.10:9095/cast/stream"
        );
        assert_eq!(p["media"]["streamType"], "LIVE");
        assert_eq!(
            p["media"]["contentType"],
            "audio/L16; rate=44100; channels=2"
        );
        assert_eq!(p["autoplay"], true);
        assert_eq!(p["media"]["metadata"]["title"], "Auris");
    }

    #[test]
    fn media_cmd_seek_has_current_time_28() {
        let seek = media_cmd_msg(7, "web-3", "SEEK", 99, Some(12.5));
        let p: serde_json::Value =
            serde_json::from_str(seek.payload_utf8.as_ref().unwrap()).unwrap();
        assert_eq!(p["type"], "SEEK");
        assert_eq!(p["mediaSessionId"], 99);
        assert_eq!(p["currentTime"], 12.5);
        let play = media_cmd_msg(8, "web-3", "PLAY", 99, None);
        let p2: serde_json::Value =
            serde_json::from_str(play.payload_utf8.as_ref().unwrap()).unwrap();
        assert_eq!(p2["type"], "PLAY");
        assert!(
            p2.get("currentTime").is_none(),
            "PLAY ne doit pas porter currentTime"
        );
    }

    #[test]
    fn set_volume_msg_payload_28() {
        let m = set_volume_msg(0.5, true, 3);
        assert_eq!(m.namespace, NS_RECEIVER);
        let p: serde_json::Value = serde_json::from_str(m.payload_utf8.as_ref().unwrap()).unwrap();
        assert_eq!(p["type"], "SET_VOLUME");
        assert_eq!(p["volume"]["level"], 0.5);
        assert_eq!(p["volume"]["muted"], true);
    }

    // ----- parsers -----

    #[test]
    fn parse_receiver_status_28() {
        let payload = r#"{"requestId":1,"status":{"volume":{"level":0.4,"muted":false},"applications":[{"appId":"CC1AD845","displayName":"Default Media Receiver","sessionId":"s-1","transportId":"web-3","statusText":""}]}}"#;
        // RECEIVER_STATUS has no top-level "type" — the namespace carries it
        assert_eq!(parse_payload_type(payload), None);
        assert_eq!(
            parse_payload_type(r#"{"type":"PING"}"#).as_deref(),
            Some("PING")
        );
        let rs = parse_receiver_status(payload).unwrap();
        assert_eq!(rs.volume_level, Some(0.4));
        assert!(!rs.muted);
        assert_eq!(rs.apps.len(), 1);
        let app = find_app(&rs, DEFAULT_MEDIA_RECEIVER_APP_ID).unwrap();
        assert_eq!(app.transport_id, "web-3");
        assert_eq!(app.session_id, "s-1");
        // no app -> find_app None
        assert!(find_app(&rs, "E8C28D3C").is_none());
        // garbage -> None
        assert!(parse_receiver_status("not json").is_none());
        assert!(parse_receiver_status("{\"status\":{}}").is_some());
    }

    #[test]
    fn parse_media_status_28() {
        let payload = r#"{"requestId":42,"status":[{"mediaSessionId":99,"playerState":"PLAYING","currentTime":3.25,"idleReason":"NONE"}]}"#;
        assert_eq!(parse_payload_type(payload), None);
        let ms = parse_media_status(payload).unwrap();
        assert_eq!(ms.request_id, Some(42));
        assert_eq!(ms.media_session_id, Some(99));
        assert_eq!(ms.player_state.as_deref(), Some("PLAYING"));
        assert_eq!(ms.current_time, Some(3.25));
        assert!(parse_media_status("{\"status\":[]}").is_some());
        assert!(parse_media_status("nope").is_none());
    }

    // ----- stream helpers -----

    #[test]
    fn l16_content_type_28() {
        assert_eq!(
            l16_content_type(44100, 2),
            "audio/L16; rate=44100; channels=2"
        );
        assert_eq!(
            l16_content_type(48000, 2),
            "audio/L16; rate=48000; channels=2"
        );
    }

    #[test]
    fn stream_url_28() {
        assert_eq!(
            stream_url("http://192.168.1.10:9095"),
            "http://192.168.1.10:9095/cast/stream"
        );
        assert_eq!(
            stream_url("http://192.168.1.10:9095/"),
            "http://192.168.1.10:9095/cast/stream"
        );
    }

    #[test]
    fn f32_to_s16_clamped_28() {
        let out = f32_to_s16_le(&[0.0, 1.0, -1.0, 2.0, -2.0, 0.5]);
        assert_eq!(out.len(), 6 * 2);
        let v: Vec<i16> = out
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c))
            .collect();
        assert_eq!(v, vec![0, 32767, -32768, 32767, -32768, 16384]);
    }

    // ----- mDNS -----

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
        assert_eq!(&q[0..2], &[0, 0]); // id
        assert_eq!(&q[4..6], &[0, 1]); // QDCOUNT = 1
        assert_eq!(&q[6..12], &[0, 0, 0, 0, 0, 0]); // AN/NS/AR = 0
        let qname = qname_encode(GOOGLECAST_SERVICE);
        assert!(q[12..12 + qname.len()] == qname[..]);
        let tail = &q[12 + qname.len()..];
        assert_eq!(tail, &[0x00, 0x0C, 0x80, 0x01]); // PTR, class IN|QU
    }

    /// Builds a DNS response with the given answers (names written
    /// uncompressed; `ptr_from` offset lets one name use a 0xC0 pointer).
    fn build_response(answers: &[(String, u16, Vec<u8>)]) -> Vec<u8> {
        let mut msg = vec![0xAB, 0xCD, 0x81, 0x80, 0, 0, 0, 0, 0, 0, 0, 0];
        let an = answers.len() as u16;
        msg[6] = (an >> 8) as u8;
        msg[7] = an as u8;
        for (name, rtype, rdata) in answers {
            msg.extend_from_slice(&qname_encode(name));
            msg.extend_from_slice(&rtype.to_be_bytes());
            msg.extend_from_slice(&1u16.to_be_bytes()); // class IN
            msg.extend_from_slice(&300u32.to_be_bytes()); // ttl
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
        // PTR rdata = instance qname
        let ptr_rdata = qname_encode(inst);
        // SRV rdata = prio(2) weight(2) port(2) target qname
        let mut srv_rdata = vec![0, 0, 0, 10];
        srv_rdata.extend_from_slice(&8009u16.to_be_bytes());
        srv_rdata.extend_from_slice(&qname_encode(host));
        // TXT rdata = one length-prefixed string per item
        let mut txt_rdata = Vec::new();
        for item in ["fn=Salle TV", "md=Chromecast", "id=abcdef123456"] {
            txt_rdata.push(item.len() as u8);
            txt_rdata.extend_from_slice(item.as_bytes());
        }
        // A rdata = 4 bytes
        let a_rdata = vec![192, 168, 1, 50];
        let msg = build_response(&[
            (svc.to_string(), 12, ptr_rdata),
            (inst.to_string(), 33, srv_rdata),
            (inst.to_string(), 16, txt_rdata),
            (host.to_string(), 1, a_rdata),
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
        // 1 question (the service qname at offset 12) + 1 answer whose NAME
        // is a pointer to offset 12 and whose PTR rdata is a pointer to the
        // "_tcp.local." label inside that qname (offset 12 + 1 + 11 = 24).
        let mut msg = vec![0, 0, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
        let qname = qname_encode(GOOGLECAST_SERVICE);
        msg.extend_from_slice(&qname); // question name at offset 12
        msg.extend_from_slice(&12u16.to_be_bytes()); // QTYPE PTR
        msg.extend_from_slice(&0x8001u16.to_be_bytes()); // QCLASS IN|QU
        msg.extend_from_slice(&[0xC0, 0x0C]); // answer NAME = pointer to 12
        msg.extend_from_slice(&12u16.to_be_bytes()); // PTR
        msg.extend_from_slice(&1u16.to_be_bytes());
        msg.extend_from_slice(&60u32.to_be_bytes());
        let rdata_off = msg.len() + 2;
        msg.extend_from_slice(&2u16.to_be_bytes()); // rdlength placeholder
        msg.extend_from_slice(&[0xC0, 24]); // rdata: pointer to "_tcp.local." (offset 24)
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
        // SRV without PTR -> no device either
        let recs2 = vec![DnsRecord::Srv {
            name: "y._googlecast._tcp.local.".into(),
            port: 8009,
            target: "y.local.".into(),
        }];
        assert!(devices_from_records(&recs2).is_empty());
    }

    #[test]
    fn parse_host_port_28() {
        assert_eq!(
            parse_host_port("192.168.1.50", 8009),
            Some(("192.168.1.50".to_string(), 8009))
        );
        assert_eq!(
            parse_host_port("192.168.1.50:8010", 8009),
            Some(("192.168.1.50".to_string(), 8010))
        );
        assert_eq!(
            parse_host_port("http://tv.local:8009/", 8009),
            Some(("tv.local".to_string(), 8009))
        );
        assert_eq!(
            parse_host_port("tv.local", 8009),
            Some(("tv.local".to_string(), 8009))
        );
        assert!(parse_host_port("", 8009).is_none());
        assert!(parse_host_port("host:notaport", 8009).is_none());
        assert!(parse_host_port(":8009", 8009).is_none());
    }

    /// Full session over an in-memory duplex stream: CONNECT out, receiver
    /// status / media status in, PING -> PONG, clean shutdown.
    #[tokio::test]
    async fn session_duplex_28() {
        use std::time::Duration;
        let (a, mut b) = tokio::io::duplex(64 * 1024);
        let state = Arc::new(RwLock::new(ConnState {
            open: true,
            ..Default::default()
        }));
        let (tx, rx) = tokio::sync::mpsc::channel::<CastMessage>(16);
        spawn_session(a, state.clone(), rx);
        // outgoing CONNECT goes through the pump
        tx.send(connect_msg()).await.unwrap();
        let mut buf = Vec::new();
        let m = read_frame(&mut b, &mut buf).await.unwrap();
        assert_eq!(m, connect_msg());
        // incoming RECEIVER_STATUS updates the shared state
        let rs = r#"{"requestId":1,"status":{"volume":{"level":0.5,"muted":false},"applications":[{"appId":"CC1AD845","displayName":"Default Media Receiver","sessionId":"s1","transportId":"web-3"}]}}"#;
        write_frame(
            &mut b,
            &CastMessage::string(NS_RECEIVER, SENDER_ID, rs.into()),
        )
        .await
        .unwrap();
        assert!(
            CastHub::wait_for(&state, |st| st.receiver.is_some(), Duration::from_secs(2)).await
        );
        {
            let st = state.read().unwrap();
            let app = find_app(st.receiver.as_ref().unwrap(), DEFAULT_MEDIA_RECEIVER_APP_ID)
                .unwrap()
                .clone();
            assert_eq!(app.transport_id, "web-3");
        }
        // heartbeat PING from the receiver -> automatic PONG
        let ping = CastMessage::string(NS_HEARTBEAT, SENDER_ID, r#"{"type":"PING"}"#.into());
        write_frame(&mut b, &ping).await.unwrap();
        let pong = read_frame(&mut b, &mut buf).await.unwrap();
        assert_eq!(pong.namespace, NS_HEARTBEAT);
        assert_eq!(pong.payload_utf8.as_deref(), Some(r#"{"type":"PONG"}"#));
        // MEDIA_STATUS updates the media state
        let ms = r#"{"requestId":9,"status":[{"mediaSessionId":42,"playerState":"PLAYING","currentTime":1.0}]}"#;
        write_frame(&mut b, &CastMessage::string(NS_MEDIA, SENDER_ID, ms.into()))
            .await
            .unwrap();
        assert!(
            CastHub::wait_for(
                &state,
                |st| st.media.as_ref().and_then(|m| m.media_session_id) == Some(42),
                Duration::from_secs(2)
            )
            .await
        );
        // closing the sender channel ends the session (open = false)
        drop(tx);
        assert!(
            CastHub::wait_for(&state, |st| !st.open, Duration::from_secs(2)).await,
            "la session doit se fermer quand le canal d'envoi est ferme"
        );
    }

    /// A mock link records everything sent through it (also used by api_cast.rs).
    #[tokio::test]
    async fn mock_connector_records_28() {
        use std::time::Duration;
        let sent: Arc<Mutex<Vec<CastMessage>>> = Arc::new(Mutex::new(Vec::new()));
        let preset = ConnState {
            open: true,
            receiver: Some(ReceiverStatus {
                volume_level: Some(0.5),
                muted: false,
                apps: vec![AppStatus {
                    app_id: DEFAULT_MEDIA_RECEIVER_APP_ID.into(),
                    display_name: "Default Media Receiver".into(),
                    session_id: "s1".into(),
                    transport_id: "web-3".into(),
                }],
            }),
            media: None,
        };
        let connector = mock_connector(sent.clone(), preset);
        let dev = CastDevice {
            id: "manual:192.168.1.50:8009".into(),
            name: "Salle TV".into(),
            host: "192.168.1.50".into(),
            port: 8009,
            model: String::new(),
            txt: Vec::new(),
        };
        let state = Arc::new(RwLock::new(ConnState::default()));
        let link = connector(dev, state.clone()).await.unwrap();
        link.send(ping_msg()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0], ping_msg());
        // the preset state is visible through the link
        assert_eq!(
            find_app(
                link.state().read().unwrap().receiver.as_ref().unwrap(),
                DEFAULT_MEDIA_RECEIVER_APP_ID
            )
            .unwrap()
            .transport_id,
            "web-3"
        );
    }
}
