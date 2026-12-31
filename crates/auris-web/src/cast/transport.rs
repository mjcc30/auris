//! CastV2 framing IO, reader/writer session pump, TLS configuration, and connectors.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use auris_core::{MutexExt, RwLockExt, contain_async};
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::mdns::CastDevice;
use super::protocol::{
    CastMessage, FrameRead, MediaStatusInfo, NS_HEARTBEAT, NS_MEDIA, NS_RECEIVER, ReceiverStatus,
    connect_msg, decode_frame, encode_message, parse_media_status, parse_receiver_status, pong_msg,
};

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
                    "malformed CastV2 frame",
                ));
            }
            FrameRead::NeedMore => {
                let mut tmp = [0u8; 8192];
                let n = io.read(&mut tmp).await?;
                if n == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "CastV2 channel closed",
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

/// Polls `state` until `pred` holds or `timeout` expires.
pub async fn wait_for(
    state: &Arc<RwLock<ConnState>>,
    pred: impl Fn(&ConnState) -> bool,
    timeout: Duration,
) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if pred(&state.read_or_recover()) {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Applies one incoming message to `state`; returns an optional immediate
/// reply (PONG to a heartbeat PING).
pub fn handle_incoming(msg: &CastMessage, state: &Arc<RwLock<ConnState>>) -> Option<CastMessage> {
    match msg.namespace.as_str() {
        NS_RECEIVER => {
            if let Some(p) = &msg.payload_utf8
                && let Some(rs) = parse_receiver_status(p)
            {
                state.write_or_recover().receiver = Some(rs);
            }
        }
        NS_MEDIA => {
            if let Some(p) = &msg.payload_utf8
                && let Some(ms) = parse_media_status(p)
            {
                state.write_or_recover().media = Some(ms);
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
    mut rx: tokio::sync::mpsc::Receiver<CastMessage>,
) {
    let (mut rd, wr) = tokio::io::split(io);
    let wr = Arc::new(tokio::sync::Mutex::new(wr));
    let (done_tx, mut done_rx) = tokio::sync::watch::channel(false);

    let wr_out = wr.clone();
    let done_tx_out = done_tx.clone();
    let mut done_rx_out = done_rx.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(msg) => {
                        let mut g = wr_out.lock().await;
                        if write_frame(&mut *g, &msg).await.is_err() { break; }
                    }
                    None => break,
                },
                _ = done_rx_out.changed() => {
                    if *done_rx_out.borrow() { break; }
                }
            }
        }
        let _ = done_tx_out.send(true);
    });

    tokio::spawn(async move {
        let mut buf: Vec<u8> = Vec::new();
        // a panic on what the device sent closes this connection only (#1129)
        let _ = contain_async(async {
            loop {
                tokio::select! {
                    res = read_frame(&mut rd, &mut buf) => match res {
                        Ok(msg) => {
                            if let Some(reply) = handle_incoming(&msg, &state) {
                                let mut g = wr.lock().await;
                                if write_frame(&mut *g, &reply).await.is_err() { break; }
                            }
                        }
                        Err(_) => break,
                    },
                    _ = done_rx.changed() => {
                        if *done_rx.borrow() { break; }
                    }
                }
            }
        })
        .await;
        state.write_or_recover().open = false;
        let _ = done_tx.send(true);
    });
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
                .map_err(|e| format!("cast link closed: {e}"))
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
        .expect("default TLS versions")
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
                .map_err(|e| format!("TLS to {}: {e}", dev.host))?;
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
            *state.write_or_recover() = preset;
            let (tx, mut rx) = tokio::sync::mpsc::channel::<CastMessage>(64);
            tokio::spawn(async move {
                while let Some(m) = rx.recv().await {
                    sent.lock_or_recover().push(m);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cast::protocol::{
        AppStatus, DEFAULT_MEDIA_RECEIVER_APP_ID, SENDER_ID, find_app, ping_msg,
    };

    #[tokio::test]
    async fn session_duplex_28() {
        let (a, mut b) = tokio::io::duplex(64 * 1024);
        let state = Arc::new(RwLock::new(ConnState {
            open: true,
            ..Default::default()
        }));
        let (tx, rx) = tokio::sync::mpsc::channel::<CastMessage>(16);
        spawn_session(a, state.clone(), rx);
        tx.send(connect_msg()).await.unwrap();
        let mut buf = Vec::new();
        let m = read_frame(&mut b, &mut buf).await.unwrap();
        assert_eq!(m, connect_msg());
        let rs = r#"{"requestId":1,"status":{"volume":{"level":0.5,"muted":false},"applications":[{"appId":"CC1AD845","displayName":"Default Media Receiver","sessionId":"s1","transportId":"web-3"}]}}"#;
        write_frame(
            &mut b,
            &CastMessage::string(NS_RECEIVER, SENDER_ID, rs.into()),
        )
        .await
        .unwrap();
        assert!(wait_for(&state, |st| st.receiver.is_some(), Duration::from_secs(2)).await);
        {
            let st = state.read().unwrap();
            let app = find_app(st.receiver.as_ref().unwrap(), DEFAULT_MEDIA_RECEIVER_APP_ID)
                .unwrap()
                .clone();
            assert_eq!(app.transport_id, "web-3");
        }
        let ping = CastMessage::string(NS_HEARTBEAT, SENDER_ID, r#"{"type":"PING"}"#.into());
        write_frame(&mut b, &ping).await.unwrap();
        let pong = read_frame(&mut b, &mut buf).await.unwrap();
        assert_eq!(pong.namespace, NS_HEARTBEAT);
        assert_eq!(pong.payload_utf8.as_deref(), Some(r#"{"type":"PONG"}"#));
        let ms = r#"{"requestId":9,"status":[{"mediaSessionId":42,"playerState":"PLAYING","currentTime":1.0}]}"#;
        write_frame(&mut b, &CastMessage::string(NS_MEDIA, SENDER_ID, ms.into()))
            .await
            .unwrap();
        assert!(
            wait_for(
                &state,
                |st| st.media.as_ref().and_then(|m| m.media_session_id) == Some(42),
                Duration::from_secs(2)
            )
            .await
        );
        drop(tx);
        assert!(
            wait_for(&state, |st| !st.open, Duration::from_secs(2)).await,
            "session must close when sender channel drops"
        );
    }

    #[tokio::test]
    async fn mock_connector_records_28() {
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
        let link = connector(dev, state).await.unwrap();
        link.send(ping_msg()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0], ping_msg());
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
