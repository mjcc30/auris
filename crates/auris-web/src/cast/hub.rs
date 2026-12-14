//! Chromecast hub: mDNS discovery, CastV2 session lifecycle, and output selection.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde::Serialize;

use auris_core::{BrowserFrame, OutputMode, PlayStatus, PlayerState};

use crate::{ApiResult, AppState};

use super::mdns::{
    CastDevice, GOOGLECAST_SERVICE, MDNS_GROUP, MDNS_PORT, build_mdns_query, devices_from_records,
    parse_dns_message,
};
use super::protocol::{
    CastMessage, DEFAULT_MEDIA_RECEIVER_APP_ID, NS_CONNECTION, RECEIVER_ID, find_app,
    get_receiver_status_msg, l16_content_type, launch_app_msg, load_msg, media_cmd_msg, stream_url,
};
use super::routes::api_err;
use super::transport::{CastLink, ConnState, Connector, default_connector, wait_for};

#[derive(Default)]
struct HubInner {
    devices: Vec<CastDevice>,
    scanning: bool,
    link: Option<Arc<dyn CastLink>>,
}

impl HubInner {
    fn upsert(&mut self, d: CastDevice) {
        if let Some(slot) = self.devices.iter_mut().find(|x| x.id == d.id) {
            *slot = d;
        } else {
            self.devices.push(d);
        }
    }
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
        self.inner.lock().unwrap().upsert(d);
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
        self.inner.lock().unwrap().scanning = true;
        let res = self.mdns_query().await;
        let mut inner = self.inner.lock().unwrap();
        inner.scanning = false;
        match res {
            Ok(devs) => {
                for d in devs {
                    inner.upsert(d);
                }
                drop(inner);
                self.status(available, None)
            }
            Err(e) => {
                drop(inner);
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
                Err(_) => break,
            }
        }
        Ok(found)
    }

    /// Periodic discovery loop (spawned by `serve`), gated on cast.enabled.
    pub async fn discovery_loop(self: Arc<Self>, settings: Arc<RwLock<auris_core::Settings>>) {
        loop {
            if settings.read().unwrap().cast.enabled {
                let _ = self.scan_once(true).await;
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
            .ok_or_else(|| format!("unknown Cast device: {id}"))?;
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
        wait_for(state, pred, timeout).await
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

    fn app_transport_state(st: &ConnState) -> Option<String> {
        st.receiver
            .as_ref()
            .and_then(|r| find_app(r, DEFAULT_MEDIA_RECEIVER_APP_ID))
            .map(|a| a.transport_id.clone())
    }

    fn find_device(&self, id: &str) -> ApiResult<CastDevice> {
        let devs = self.devices();
        devs.iter()
            .find(|d| d.id == id || d.name == id)
            .cloned()
            .ok_or_else(|| {
                let known = devs
                    .iter()
                    .map(|d| d.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                api_err(format!(
                    "appareil Cast introuvable: {id} (lancer un scan ?) — connus: {known}"
                ))
            })
    }

    /// Selects the Cast device `id` as the audio output: connects, launches
    /// the Default Media Receiver if needed, switches the engine to cast mode
    /// and LOADs the live PCM stream. Persists `cast:<name>` + mode Cast.
    pub async fn set_output(&self, s: &AppState, id: &str) -> ApiResult<PlayerState> {
        let dev = self.find_device(id)?;
        let link = self.connect(&dev.id).await.map_err(api_err)?;
        let state = link.state().clone();
        wait_for(&state, |st| st.receiver.is_some(), Duration::from_secs(5)).await;
        if Self::app_transport_state(&state.read().unwrap()).is_none() {
            let rid = self.next_request_id();
            link.send(launch_app_msg(DEFAULT_MEDIA_RECEIVER_APP_ID, rid))
                .await
                .map_err(api_err)?;
            wait_for(
                &state,
                |st| Self::app_transport_state(st).is_some(),
                Duration::from_secs(8),
            )
            .await;
        }
        let transport = Self::app_transport_state(&state.read().unwrap()).ok_or_else(|| {
            api_err(format!(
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
            .map_err(api_err)?;
        wait_for(
            &state,
            |st| st.media.as_ref().and_then(|m| m.media_session_id).is_some(),
            Duration::from_secs(8),
        )
        .await;
        self.log_line(format!("LOAD to « {} » ({url}, {ct})", dev.name));
        self.spawn_reload_watcher(link.clone(), base, (rate, channels));
        self.spawn_control_forwarder(link);
        s.persist_player(Some(format!("cast:{}", dev.name)), OutputMode::Cast);
        Ok(s.engine.state())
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
                    Ok(BrowserFrame::Spec { rate, channels }) if (rate, channels) != loaded => {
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
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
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
                        let stop_target = {
                            let rd = state.read().unwrap();
                            rd.media
                                .as_ref()
                                .and_then(|m| m.media_session_id)
                                .zip(Self::app_transport_state(&rd))
                        };
                        let Some((sid, transport)) = stop_target else {
                            continue;
                        };
                        let cmd = match st.status {
                            PlayStatus::Playing => "PLAY",
                            PlayStatus::Paused => "PAUSE",
                            PlayStatus::Stopped => "STOP",
                        };
                        let id = rid.fetch_add(1, Ordering::Relaxed);
                        let _ = link
                            .send(media_cmd_msg(id, &transport, cmd, sid, None))
                            .await;
                    }
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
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
            // RwLockReadGuard is not Send: extract owned values before awaiting.
            let stop = {
                let rd = state.read().unwrap();
                rd.media
                    .as_ref()
                    .and_then(|m| m.media_session_id)
                    .zip(Self::app_transport_state(&rd))
            };
            if let Some((sid, transport)) = stop {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cast::protocol::{AppStatus, ReceiverStatus};

    fn sample_dev(id: &str, name: &str, port: u16) -> CastDevice {
        CastDevice {
            id: id.into(),
            name: name.into(),
            host: "192.168.1.50".into(),
            port,
            model: "Chromecast".into(),
            txt: Vec::new(),
        }
    }

    #[test]
    fn hub_upsert_replaces_existing_device_28() {
        let mut inner = HubInner::default();
        inner.upsert(sample_dev("id-1", "TV Old", 8009));
        inner.upsert(sample_dev("id-2", "Kitchen", 8009));
        inner.upsert(sample_dev("id-1", "TV New", 8010));
        assert_eq!(inner.devices.len(), 2);
        assert_eq!(inner.devices[0].name, "TV New");
        assert_eq!(inner.devices[0].port, 8010);
        assert_eq!(inner.devices[1].name, "Kitchen");
    }

    #[test]
    fn app_transport_state_finds_default_receiver_28() {
        let empty = ConnState::default();
        assert_eq!(CastHub::app_transport_state(&empty), None);

        let with_app = ConnState {
            open: true,
            receiver: Some(ReceiverStatus {
                volume_level: None,
                muted: false,
                apps: vec![AppStatus {
                    app_id: DEFAULT_MEDIA_RECEIVER_APP_ID.into(),
                    display_name: "Default Media Receiver".into(),
                    session_id: "s1".into(),
                    transport_id: "web-9".into(),
                }],
            }),
            media: None,
        };
        assert_eq!(
            CastHub::app_transport_state(&with_app).as_deref(),
            Some("web-9")
        );
    }
}
