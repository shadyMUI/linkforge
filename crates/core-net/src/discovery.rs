//! mDNS / DNS-SD discovery (ARCHITECTURE §4.3).
//!
//! Advertises `_linkforge._udp.local.` with the TXT records `v`, `id`, `name`,
//! `tier` and `fp`. Discovery only finds candidates: a peer is dialled only if
//! its full certificate fingerprint is already pinned, or the user scans a QR.

use crate::error::NetError;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::collections::HashMap;
use std::net::IpAddr;
use tokio::sync::mpsc;

/// Service type used on the local link.
pub const SERVICE_TYPE: &str = "_linkforge._udp.local.";

const TXT_VERSION: &str = "v";
const TXT_ID: &str = "id";
const TXT_NAME: &str = "name";
const TXT_TIER: &str = "tier";
const TXT_FP: &str = "fp";

/// A peer found on the local link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredPeer {
    /// Short device id from the `id` TXT record.
    pub device_id: String,
    /// Display name from the `name` TXT record.
    pub name: String,
    /// Advisory tier (`base` or `pro`).
    pub tier: String,
    /// First 16 hex characters of the certificate fingerprint.
    pub fingerprint_prefix: String,
    /// Resolved addresses.
    pub addresses: Vec<IpAddr>,
    /// QUIC UDP port.
    pub port: u16,
    /// Full service instance name.
    pub fullname: String,
}

impl DiscoveredPeer {
    /// Preferred address: first IPv4 if present, else first address.
    #[must_use]
    pub fn preferred_address(&self) -> Option<IpAddr> {
        self.addresses
            .iter()
            .find(|addr| addr.is_ipv4())
            .or_else(|| self.addresses.first())
            .copied()
    }
}

/// Advertises this device on the local link.
pub struct Advertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl std::fmt::Debug for Advertiser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Advertiser")
            .field("fullname", &self.fullname)
            .finish_non_exhaustive()
    }
}

impl Advertiser {
    /// Register the service. `addresses` must not be empty.
    pub fn start(
        device_id: &str,
        name: &str,
        tier: &str,
        fingerprint_prefix: &str,
        port: u16,
        addresses: &[IpAddr],
    ) -> Result<Self, NetError> {
        let daemon = ServiceDaemon::new().map_err(|err| NetError::Discovery(err.to_string()))?;
        let info = service_info(device_id, name, tier, fingerprint_prefix, port, addresses)?;
        let fullname = info.get_fullname().to_owned();
        daemon
            .register(info)
            .map_err(|err| NetError::Discovery(err.to_string()))?;
        Ok(Self { daemon, fullname })
    }

    /// Full service instance name.
    #[must_use]
    pub fn fullname(&self) -> &str {
        &self.fullname
    }

    /// Stop advertising.
    pub fn stop(&self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

impl Drop for Advertiser {
    fn drop(&mut self) {
        self.stop();
    }
}

fn service_info(
    device_id: &str,
    name: &str,
    tier: &str,
    fingerprint_prefix: &str,
    port: u16,
    addresses: &[IpAddr],
) -> Result<ServiceInfo, NetError> {
    if addresses.is_empty() {
        return Err(NetError::InvalidField("advertised addresses"));
    }
    if device_id.len() != 8 {
        return Err(NetError::InvalidField("device_id length"));
    }
    if name.is_empty() || name.len() > 63 {
        return Err(NetError::InvalidField("device name length"));
    }

    let mut properties = HashMap::new();
    properties.insert(TXT_VERSION.to_owned(), "1".to_owned());
    properties.insert(TXT_ID.to_owned(), device_id.to_owned());
    properties.insert(TXT_NAME.to_owned(), name.to_owned());
    properties.insert(TXT_TIER.to_owned(), tier.to_owned());
    properties.insert(TXT_FP.to_owned(), fingerprint_prefix.to_owned());

    ServiceInfo::new(
        SERVICE_TYPE,
        &format!("{name} ({device_id})"),
        &format!("{device_id}.local."),
        addresses,
        port,
        properties,
    )
    .map_err(|err| NetError::Discovery(err.to_string()))
}

/// Browses for peers on the local link.
pub struct Browser {
    daemon: ServiceDaemon,
    peers: mpsc::Receiver<DiscoveredPeer>,
}

impl std::fmt::Debug for Browser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Browser { .. }")
    }
}

impl Browser {
    /// Start browsing.
    pub fn start() -> Result<Self, NetError> {
        let daemon = ServiceDaemon::new().map_err(|err| NetError::Discovery(err.to_string()))?;
        let events = daemon
            .browse(SERVICE_TYPE)
            .map_err(|err| NetError::Discovery(err.to_string()))?;
        let (tx, rx) = mpsc::channel(32);

        // mdns-sd delivers events on a blocking channel; bridge it into the
        // async world without polling.
        std::thread::spawn(move || {
            while let Ok(event) = events.recv() {
                if let ServiceEvent::ServiceResolved(resolved) = event {
                    if let Some(peer) = peer_from_resolved(&resolved) {
                        if tx.blocking_send(peer).is_err() {
                            break;
                        }
                    }
                }
            }
        });

        Ok(Self { daemon, peers: rx })
    }

    /// Next discovered peer, or `None` after shutdown.
    pub async fn next_peer(&mut self) -> Option<DiscoveredPeer> {
        self.peers.recv().await
    }

    /// Stop browsing.
    pub fn stop(&self) {
        let _ = self.daemon.shutdown();
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.stop();
    }
}

fn peer_from_resolved(resolved: &mdns_sd::ResolvedService) -> Option<DiscoveredPeer> {
    let device_id = resolved.get_property_val_str(TXT_ID)?.to_owned();
    if device_id.len() != 8 {
        return None;
    }
    let name = resolved
        .get_property_val_str(TXT_NAME)
        .unwrap_or_default()
        .to_owned();
    let tier = resolved
        .get_property_val_str(TXT_TIER)
        .unwrap_or_default()
        .to_owned();
    let fingerprint_prefix = resolved
        .get_property_val_str(TXT_FP)
        .unwrap_or_default()
        .to_owned();
    let mut addresses: Vec<IpAddr> = resolved
        .get_addresses()
        .iter()
        .map(mdns_sd::ScopedIp::to_ip_addr)
        .collect();
    addresses.sort();
    addresses.dedup();

    Some(DiscoveredPeer {
        device_id,
        name,
        tier,
        fingerprint_prefix,
        addresses,
        port: resolved.get_port(),
        fullname: resolved.get_fullname().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_info_carries_required_txt_records() {
        let addresses = ["192.168.1.20".parse::<IpAddr>().unwrap()];
        let info = service_info(
            "00ff11aa",
            "Battlestation",
            "base",
            "0123456789abcdef",
            51_234,
            &addresses,
        )
        .unwrap();
        assert_eq!(info.get_property_val_str(TXT_VERSION), Some("1"));
        assert_eq!(info.get_property_val_str(TXT_ID), Some("00ff11aa"));
        assert_eq!(info.get_property_val_str(TXT_NAME), Some("Battlestation"));
        assert_eq!(info.get_property_val_str(TXT_TIER), Some("base"));
        assert_eq!(info.get_property_val_str(TXT_FP), Some("0123456789abcdef"));
        assert_eq!(info.get_port(), 51_234);
        assert!(info.get_fullname().contains("Battlestation"));
    }

    #[test]
    fn rejects_bad_inputs() {
        let addresses = ["192.168.1.20".parse::<IpAddr>().unwrap()];
        assert!(service_info("short", "x", "base", "f", 1, &addresses).is_err());
        assert!(service_info("00ff11aa", "x", "base", "f", 1, &[]).is_err());
        assert!(service_info("00ff11aa", "", "base", "f", 1, &addresses).is_err());
    }

    #[test]
    fn prefers_ipv4_address() {
        let peer = DiscoveredPeer {
            device_id: "00ff11aa".to_owned(),
            name: "x".to_owned(),
            tier: "base".to_owned(),
            fingerprint_prefix: String::new(),
            addresses: vec!["fe80::1".parse().unwrap(), "192.168.1.2".parse().unwrap()],
            port: 1,
            fullname: "x".to_owned(),
        };
        assert_eq!(
            peer.preferred_address(),
            Some("192.168.1.2".parse().unwrap())
        );
    }
}
