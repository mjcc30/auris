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

mod hub;
mod mdns;
mod protocol;
mod routes;
mod transport;

pub use hub::{ActiveCast, CastHub, CastStatus};
pub use mdns::{
    CastDevice, DnsRecord, GOOGLECAST_SERVICE, MDNS_GROUP, MDNS_PORT, build_mdns_query,
    devices_from_records, parse_dns_message, qname_encode, txt_get,
};
pub use protocol::{
    AppStatus, CAST_PORT, CastMessage, DEFAULT_MEDIA_RECEIVER_APP_ID, FrameRead, MAX_FRAME,
    MediaStatusInfo, NS_CONNECTION, NS_HEARTBEAT, NS_MEDIA, NS_RECEIVER, RECEIVER_ID,
    ReceiverStatus, SENDER_ID, connect_msg, decode_frame, encode_message, encode_varint,
    f32_to_s16_le, find_app, get_receiver_status_msg, l16_content_type, launch_app_msg, load_msg,
    media_cmd_msg, parse_media_status, parse_payload_type, parse_receiver_status, ping_msg,
    pong_msg, set_volume_msg, stop_app_msg, stream_url,
};
pub use routes::{
    AddBody, IdBody, ScanBody, get_devices, get_stream, parse_host_port, post_add, post_connect,
    post_disconnect, post_output, post_scan, post_stop,
};
pub(crate) use routes::{protected_router, public_router};
pub use transport::{
    CastLink, ChannelLink, ConnState, Connector, default_connector, handle_incoming,
    mock_connector, read_frame, spawn_session, tls_client_config, write_frame,
};
