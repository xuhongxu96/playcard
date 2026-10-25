//! mDNS advertisement and browsing of LAN rooms.
//!
//! Apple platforms use the system Bonjour/DNS-SD stack. Raw multicast sockets
//! (`mdns-sd`) need the Multicast Networking entitlement on iOS, so a normal
//! signed build can advertise but never browse. Bonjour uses the shared system
//! responder and works with the standard local-network permission.

use std::net::IpAddr;
use std::time::Duration;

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

/// Keeps a platform mDNS registration alive; dropping it stops advertising.
pub struct Advertiser {
    stop: Option<Box<dyn FnOnce() + Send>>,
}

impl Advertiser {
    pub fn shutdown(mut self) {
        if let Some(stop) = self.stop.take() {
            stop();
        }
    }
}

impl Drop for Advertiser {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop();
        }
    }
}

/// mDNS-SD instance labels are limited to 63 bytes. The full room name is kept
/// in the TXT record, so truncating the label is safe.
fn instance_name(room: &str) -> String {
    let mut label = String::new();
    for c in room.chars().filter(|c| *c != '.') {
        if label.len() + c.len_utf8() > 60 {
            break;
        }
        label.push(c);
    }
    if label.is_empty() {
        "PlayCard".into()
    } else {
        label
    }
}

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
pub(crate) fn advertise(room: &str, port: u16, addrs: &[IpAddr]) -> Result<Advertiser, HostError> {
    use mdns_sd::{ServiceDaemon, ServiceInfo};

    let mdns = ServiceDaemon::new().map_err(|e| HostError::Mdns(e.to_string()))?;
    let instance = instance_name(room);
    let host = format!("playcard-{port}.local.");
    let props = [("room", room), ("v", "1")];
    let info = ServiceInfo::new(SERVICE_TYPE, &instance, &host, addrs, port, &props[..])
        .map_err(|e| HostError::Mdns(e.to_string()))?;
    mdns.register(info).map_err(|e| HostError::Mdns(e.to_string()))?;
    Ok(Advertiser { stop: Some(Box::new(move || { let _ = mdns.shutdown(); })) })
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
pub(crate) fn advertise(room: &str, port: u16, _addrs: &[IpAddr]) -> Result<Advertiser, HostError> {
    use zeroconf::prelude::*;
    use zeroconf::{MdnsService, ServiceType, TxtRecord};

    let service_type =
        ServiceType::new("playcard", "tcp").map_err(|e| HostError::Mdns(e.to_string()))?;
    let mut service = MdnsService::new(service_type, port);
    service.set_name(&instance_name(room));
    service.set_registered_callback(Box::new(|_result, _context| {}));

    let mut txt = TxtRecord::new();
    txt.insert("room", room).map_err(|e| HostError::Mdns(e.to_string()))?;
    txt.insert("v", "1").map_err(|e| HostError::Mdns(e.to_string()))?;
    service.set_txt_record(txt);

    let event_loop = service.register().map_err(|e| HostError::Mdns(e.to_string()))?;
    let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("playcard-bonjour".into())
        .spawn(move || {
            // The service owns the registration callback context; keep it alive
            // for as long as the event loop is polled.
            let _service = service;
            loop {
                match stop_rx.try_recv() {
                    Ok(()) | Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
                if event_loop.poll(Duration::from_millis(200)).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| HostError::Mdns(e.to_string()))?;

    Ok(Advertiser { stop: Some(Box::new(move || { let _ = stop_tx.send(()); })) })
}

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
fn discover_blocking(wait: Duration) -> Vec<DiscoveredRoom> {
    use mdns_sd::{ServiceDaemon, ServiceEvent};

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
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn discover_blocking(wait: Duration) -> Vec<DiscoveredRoom> {
    use std::net::ToSocketAddrs;
    use std::sync::{Arc, Mutex};

    use zeroconf::prelude::*;
    use zeroconf::{BrowserEvent, MdnsBrowser, ServiceDiscovery, ServiceType};

    let Ok(service_type) = ServiceType::new("playcard", "tcp") else { return vec![] };
    let services = Arc::new(Mutex::new(Vec::<ServiceDiscovery>::new()));
    let sink = services.clone();

    let mut browser = MdnsBrowser::new(service_type);
    browser.set_service_callback(Box::new(move |event, _context| {
        if let Ok(BrowserEvent::Add(service)) = event {
            if let Ok(mut list) = sink.lock() {
                list.push(service);
            }
        }
    }));

    let Ok(event_loop) = browser.browse_services() else { return vec![] };
    let deadline = std::time::Instant::now() + wait;
    while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
        if event_loop.poll(left.min(Duration::from_millis(100))).is_err() {
            break;
        }
    }

    let discovered = std::mem::take(&mut *services.lock().unwrap());
    let mut found = Vec::new();
    for service in discovered {
        let name = service
            .txt()
            .as_ref()
            .and_then(|txt| txt.get("room"))
            .unwrap_or_else(|| service.name().clone());
        let port = *service.port();
        let mut addrs = Vec::new();
        // `zeroconf` casts the first address to IPv4. When Bonjour resolves an
        // AAAA record first this yields 0.0.0.0, so ignore unusable values ...
        if let Ok(ip) = service.address().parse::<IpAddr>() {
            if !ip.is_unspecified() {
                addrs.push(ip);
            }
        }
        // ... and resolve the advertised hostname to get all A/AAAA records.
        if let Ok(resolved) = (service.host_name().as_str(), port).to_socket_addrs() {
            addrs.extend(resolved.map(|socket| socket.ip()));
        }
        addrs.sort();
        addrs.dedup();
        let room = DiscoveredRoom { name, addrs, port };
        if !room.addrs.is_empty() && !found.contains(&room) {
            found.push(room);
        }
    }
    found
}

/// Browse for rooms for `wait`, then return what was found.
pub async fn discover(wait: Duration) -> Vec<DiscoveredRoom> {
    tokio::task::spawn_blocking(move || discover_blocking(wait)).await.unwrap_or_default()
}
