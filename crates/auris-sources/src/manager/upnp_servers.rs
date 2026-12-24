//! UPnP media servers seen from the manager: cached discovery, browse and stat.

use auris_core::{AurisError, BrowseEntry, MutexExt, Result};

use super::SourcesManager;
use crate::upnp::{self, UpnpDevice};

/// SSDP discovery cache validity duration (avoids an M-SEARCH on every
/// navigation into a UPnP folder).
const UPNP_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(30);

impl SourcesManager {
    /// UPnP discovery of LAN media servers, cached
    /// (`UPNP_CACHE_TTL`) to avoid re-sending M-SEARCH on every browse.
    pub fn discover_upnp(&self) -> Vec<UpnpDevice> {
        {
            let cache = self.upnp_cache.lock_or_recover();
            if let Some((t, devs)) = &*cache
                && t.elapsed() < UPNP_CACHE_TTL
            {
                return devs.clone();
            }
        }
        self.refresh_upnp()
    }

    /// Forces a fresh SSDP discovery and updates the cache.
    pub fn refresh_upnp(&self) -> Vec<UpnpDevice> {
        let devs = upnp::discover(std::time::Duration::from_secs(2));
        *self.upnp_cache.lock_or_recover() = Some((std::time::Instant::now(), devs.clone()));
        devs
    }

    /// Finds the device and object_id of a `upnp://<location>[/<object_id>]` URI.
    /// UPnP object_ids contain '/': we match by prefix on the location of
    /// discovered devices (source of truth), then fall back to
    /// parse_upnp_uri. If no device is cached, a forced discovery is
    /// attempted once.
    fn resolve_upnp_uri(&self, uri: &str) -> Result<(UpnpDevice, String)> {
        let mut devs = self.discover_upnp();
        for attempt in 0..2 {
            for dev in &devs {
                let root = format!("upnp://{}", dev.location);
                if uri == root {
                    return Ok((dev.clone(), "0".to_string()));
                }
                if let Some(object_id) = uri.strip_prefix(&format!("{}/", root)) {
                    return Ok((dev.clone(), object_id.to_string()));
                }
            }
            if attempt == 0 && devs.is_empty() {
                devs = self.refresh_upnp();
            } else {
                break;
            }
        }
        let (loc, object_id) = upnp::parse_upnp_uri(uri)
            .ok_or_else(|| AurisError::InvalidUri(auris_core::public_link(uri)))?;
        let dev = devs
            .into_iter()
            .find(|d| d.location == loc)
            .ok_or_else(|| {
                AurisError::Network(format!(
                    "serveur UPnP introuvable: {}",
                    auris_core::public_link(&loc)
                ))
            })?;
        Ok((dev, object_id))
    }

    /// Browse UPnP: uri = `upnp://<location>/<object_id>` ("0" = root).
    pub fn browse_upnp(&self, uri: &str) -> Result<Vec<BrowseEntry>> {
        let (dev, object_id) = self.resolve_upnp_uri(uri)?;
        upnp::browse(&dev, &object_id)
    }

    /// `stat` of a UPnP URI (BrowseMetadata on the object itself).
    pub fn stat_upnp(&self, uri: &str) -> Result<BrowseEntry> {
        let (dev, object_id) = self.resolve_upnp_uri(uri)?;
        upnp::stat(&dev, &object_id)
    }
}
