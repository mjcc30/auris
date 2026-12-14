//! CastV2 protobuf wire codec, JSON message builders, status parsers, and PCM helpers.

use serde::{Deserialize, Serialize};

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
    encode_varint(u64::from(binary), &mut body);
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
        match tag & 7 {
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
                let Some(data) = body.get(off..off + l) else {
                    return FrameRead::Invalid;
                };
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

fn receiver_json(namespace: &str, payload: serde_json::Value) -> CastMessage {
    CastMessage::string(namespace, RECEIVER_ID, payload.to_string())
}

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
    receiver_json(
        NS_RECEIVER,
        serde_json::json!({"type": "GET_STATUS", "requestId": request_id}),
    )
}

pub fn launch_app_msg(app_id: &str, request_id: u64) -> CastMessage {
    receiver_json(
        NS_RECEIVER,
        serde_json::json!({"type": "LAUNCH", "appId": app_id, "requestId": request_id}),
    )
}

pub fn stop_app_msg(session_id: &str, request_id: u64) -> CastMessage {
    receiver_json(
        NS_RECEIVER,
        serde_json::json!({"type": "STOP", "sessionId": session_id, "requestId": request_id}),
    )
}

/// `SET_VOLUME` on the receiver namespace (`level` 0.0–1.0).
pub fn set_volume_msg(level: f64, muted: bool, request_id: u64) -> CastMessage {
    receiver_json(
        NS_RECEIVER,
        serde_json::json!({
            "type": "SET_VOLUME",
            "volume": {"level": level, "muted": muted},
            "requestId": request_id,
        }),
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

#[derive(Deserialize)]
struct RawReceiverEnvelope {
    status: RawReceiverStatus,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawReceiverStatus {
    volume: Option<RawVolume>,
    applications: Vec<RawApp>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawVolume {
    level: Option<f64>,
    muted: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawApp {
    app_id: String,
    display_name: String,
    session_id: String,
    transport_id: String,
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
    let env: RawReceiverEnvelope = serde_json::from_str(payload).ok()?;
    let vol = env.status.volume.unwrap_or_default();
    let apps = env
        .status
        .applications
        .into_iter()
        .map(|a| AppStatus {
            app_id: a.app_id,
            display_name: a.display_name,
            session_id: a.session_id,
            transport_id: a.transport_id,
        })
        .collect();
    Some(ReceiverStatus {
        volume_level: vol.level,
        muted: vol.muted,
        apps,
    })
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMediaEnvelope {
    request_id: Option<u64>,
    status: Vec<RawMediaEntry>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawMediaEntry {
    media_session_id: Option<i64>,
    player_state: Option<String>,
    current_time: Option<f64>,
}

/// Parses a `MEDIA_STATUS` broadcast payload.
pub fn parse_media_status(payload: &str) -> Option<MediaStatusInfo> {
    let env: RawMediaEnvelope = serde_json::from_str(payload).ok()?;
    let first = env.status.into_iter().next().unwrap_or_default();
    Some(MediaStatusInfo {
        request_id: env.request_id,
        media_session_id: first.media_session_id,
        player_state: first.player_state,
        current_time: first.current_time,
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
        let scale = if clamped >= 0.0 { 32767.0 } else { 32768.0 };
        let v = (clamped * scale).round() as i32;
        out.extend_from_slice(&(v as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let len = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
        assert_eq!(len, frame.len() - 4);
        match decode_frame(&frame) {
            FrameRead::Frame(m, n) => {
                assert_eq!(n, frame.len());
                assert_eq!(m, msg);
            }
            other => panic!("expected Frame, got {other:?}"),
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
            other => panic!("expected Frame, got {other:?}"),
        }
    }

    #[test]
    fn decode_frame_truncated_28() {
        let msg = connect_msg();
        let frame = encode_message(&msg);
        assert_eq!(decode_frame(&[]), FrameRead::NeedMore);
        assert_eq!(decode_frame(&frame[..2]), FrameRead::NeedMore);
        assert_eq!(decode_frame(&frame[..frame.len() - 1]), FrameRead::NeedMore);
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

    #[test]
    fn connect_msg_fields_28() {
        let m = connect_msg();
        assert_eq!(m.namespace, NS_CONNECTION);
        assert_eq!(m.destination_id, RECEIVER_ID);
        assert_eq!(m.source_id, SENDER_ID);
        assert_eq!(m.payload_utf8.as_deref(), Some("{\"type\":\"CONNECT\"}"));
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
            "PLAY must not carry currentTime"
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

    #[test]
    fn receiver_cmd_builders_28() {
        let launch = launch_app_msg(DEFAULT_MEDIA_RECEIVER_APP_ID, 5);
        assert_eq!(launch.namespace, NS_RECEIVER);
        let lp: serde_json::Value =
            serde_json::from_str(launch.payload_utf8.as_ref().unwrap()).unwrap();
        assert_eq!(lp["type"], "LAUNCH");
        assert_eq!(lp["appId"], DEFAULT_MEDIA_RECEIVER_APP_ID);
        assert_eq!(lp["requestId"], 5);

        let stop = stop_app_msg("sess-1", 6);
        assert_eq!(stop.namespace, NS_RECEIVER);
        let sp: serde_json::Value =
            serde_json::from_str(stop.payload_utf8.as_ref().unwrap()).unwrap();
        assert_eq!(sp["type"], "STOP");
        assert_eq!(sp["sessionId"], "sess-1");
        assert_eq!(sp["requestId"], 6);
    }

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
        assert!(find_app(&rs, "E8C28D3C").is_none());
        assert!(parse_receiver_status("not json").is_none());
        assert!(parse_receiver_status("{}").is_none());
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
}
