//! mDNS advertisement and browsing of LAN rooms.

use std::net::IpAddr;
use std::time::Duration;

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::{Deserialize, Serialize};

use crate::HostError;

pub const SERVICE_TYPE: &str = "_playcard._tcp.local.";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredRoom {
    pub name: String,
    pub addrs: Vec<IpAddr>,
    pub port: u16,
}

pub(crate) fn advertise(room: &str, port: u16, addrs: &[IpAddr]) -> Result<ServiceDaemon, HostError> {
    let mdns = ServiceDaemon::new().map_err(|e| HostError::Mdns(e.to_string()))?;
    let instance: String = room.chars().filter(|c| *c != '.').take(48).collect();
    let host = format!("playcard-{port}.local.");
    let props = [("room", room), ("v", "1")];
    let info = ServiceInfo::new(SERVICE_TYPE, &instance, &host, addrs, port, &props[..])
        .map_err(|e| HostError::Mdns(e.to_string()))?;
    mdns.register(info).map_err(|e| HostError::Mdns(e.to_string()))?;
    Ok(mdns)
}

/// Browse for rooms for `wait`, then return what was found.
pub async fn discover(wait: Duration) -> Vec<DiscoveredRoom> {
    tokio::task::spawn_blocking(move || {
        let Ok(mdns) = ServiceDaemon::new() else { return vec![] };
        let Ok(rx) = mdns.browse(SERVICE_TYPE) else { return vec![] };
        let deadline = std::time::Instant::now() + wait;
        let mut found: Vec<DiscoveredRoom> = Vec::new();
        while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(ServiceEvent::ServiceResolved(info)) => {
                    let name = info.get_property_val_str("room").unwrap_or(info.get_fullname()).to_string();
                    let mut addrs: Vec<IpAddr> = info.get_addresses().iter().copied().filter(IpAddr::is_ipv4).collect();
                    addrs.sort();
                    let room = DiscoveredRoom { name, addrs, port: info.get_port() };
                    if !found.contains(&room) {
                        found.push(room);
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        let _ = mdns.shutdown();
        found
    })
    .await
    .unwrap_or_default()
}
