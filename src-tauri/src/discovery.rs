//! Device discovery: UDP broadcast announcements, mDNS (via `mdns-sd`) and
//! manual devices with periodic probes. All sources feed one registry.

use crate::config::Config;
use crate::events::AppEvent;
use crate::state::AppState;
use crate::views::DeviceView;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;

const ANNOUNCE_INTERVAL: Duration = Duration::from_secs(3);
const OFFLINE_AFTER: Duration = Duration::from_secs(12);
const REMOVE_AFTER: Duration = Duration::from_secs(600);
const MANUAL_PROBE_INTERVAL: Duration = Duration::from_secs(20);

#[derive(Clone, Serialize, Deserialize, Debug)]
struct Announce {
    v: u32,
    app: String,
    id: String,
    name: String,
    platform: String,
    version: String,
    port: u16,
}

#[derive(Clone, Debug)]
struct DeviceRecord {
    id: String,
    name: String,
    platform: String,
    version: String,
    addr: SocketAddr,
    last_seen: Instant,
    online: bool,
    manual: bool,
}

pub struct DeviceRegistry {
    devices: RwLock<HashMap<String, DeviceRecord>>,
    /// Debounces emitter bursts.
    emit_lock: Mutex<()>,
}

impl DeviceRegistry {
    pub fn new() -> Self {
        DeviceRegistry {
            devices: RwLock::new(HashMap::new()),
            emit_lock: Mutex::new(()),
        }
    }

    /// Inserts or refreshes a device. Returns true when the record is new or
    /// was previously offline (used to throttle unicast replies).
    pub fn upsert(
        &self,
        id: &str,
        name: &str,
        platform: &str,
        version: &str,
        addr: SocketAddr,
        manual: bool,
    ) -> bool {
        let mut map = self.devices.write().unwrap();
        let now = Instant::now();
        match map.get_mut(id) {
            Some(rec) => {
                let was_offline = !rec.online
                    || now.duration_since(rec.last_seen) > OFFLINE_AFTER;
                rec.name = name.to_string();
                rec.platform = platform.to_string();
                rec.version = version.to_string();
                rec.addr = addr;
                rec.last_seen = now;
                rec.online = true;
                rec.manual = rec.manual || manual;
                was_offline
            }
            None => {
                map.insert(
                    id.to_string(),
                    DeviceRecord {
                        id: id.to_string(),
                        name: name.to_string(),
                        platform: platform.to_string(),
                        version: version.to_string(),
                        addr,
                        last_seen: now,
                        online: true,
                        manual,
                    },
                );
                true
            }
        }
    }

    pub fn set_offline(&self, id: &str) {
        if let Some(rec) = self.devices.write().unwrap().get_mut(id) {
            rec.online = false;
        }
    }

    /// Marks stale devices offline and forgets long-gone ones.
    pub fn prune(&self) {
        let mut changed = false;
        {
            let mut map = self.devices.write().unwrap();
            let now = Instant::now();
            map.retain(|_, rec| {
                if rec.manual {
                    // Manual devices are managed by the probe loop.
                    rec.online = rec.online && now.duration_since(rec.last_seen) < MANUAL_PROBE_INTERVAL * 3;
                    true
                } else if now.duration_since(rec.last_seen) > REMOVE_AFTER {
                    changed = true;
                    false
                } else if rec.online && now.duration_since(rec.last_seen) > OFFLINE_AFTER {
                    rec.online = false;
                    changed = true;
                    true
                } else {
                    true
                }
            });
        }
        let _ = changed;
    }

    pub fn resolve(&self, id: &str) -> Option<SocketAddr> {
        self.devices.read().unwrap().get(id).map(|r| r.addr)
    }

    pub fn get(&self, id: &str) -> Option<DeviceView> {
        let map = self.devices.read().unwrap();
        map.get(id).map(|r| self.view_of(r, &[]))
    }

    fn view_of(&self, rec: &DeviceRecord, trusted: &[String]) -> DeviceView {
        DeviceView {
            id: rec.id.clone(),
            name: rec.name.clone(),
            platform: rec.platform.clone(),
            version: rec.version.clone(),
            addresses: vec![rec.addr.to_string()],
            trusted: trusted.iter().any(|t| t == &rec.id),
            online: rec.online,
            manual: rec.manual,
            last_seen: crate::util::now_ms(),
        }
    }

    pub fn views(&self, config: &Config) -> Vec<DeviceView> {
        let map = self.devices.read().unwrap();
        let trusted: Vec<String> = config
            .trusted_devices
            .iter()
            .map(|d| d.fingerprint.clone())
            .collect();
        let mut out: Vec<DeviceView> = map.values().map(|r| self.view_of(r, &trusted)).collect();
        out.sort_by(|a, b| {
            b.online
                .cmp(&a.online)
                .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        out
    }

    pub fn emit_devices(&self, state: &AppState) {
        // Coalesce rapid bursts into a single emit.
        let _guard = self.emit_lock.lock().unwrap();
        let views = {
            let cfg = state.config.read().unwrap();
            self.views(&cfg)
        };
        state
            .emitter
            .emit(AppEvent::Devices { devices: views });
    }
}

impl Default for DeviceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

fn bind_udp(port: u16) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    use std::convert::TryInto;
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    sock.set_reuse_address(true)?;
    sock.set_broadcast(true)?;
    sock.bind(&addr.into())?;
    let std_sock: std::net::UdpSocket = sock.try_into().unwrap();
    std_sock.set_nonblocking(true)?;
    Ok(UdpSocket::from_std(std_sock)?)
}

/// Runs the full discovery stack until the process exits.
pub async fn run_discovery(state: Arc<AppState>) {
    let port = state.port;

    let sock = match bind_udp(port) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            log::error!("UDP discovery bind on port {} failed: {}", port, e);
            state
                .emitter
                .emit(AppEvent::Toast {
                    level: "error".into(),
                    message: format!("Discovery port {} is unavailable: {}", port, e),
                });
            return;
        }
    };
    state.discovery_running.store(true, Ordering::Relaxed);
    log::info!("discovery listening on UDP {}", port);

    // Announce loop
    {
        let state = state.clone();
        let sock = sock.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(ANNOUNCE_INTERVAL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                announce(&state, &sock, port).await;
            }
        });
    }

    // Prune loop
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(3));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                state.registry.prune();
                state.registry.emit_devices(&state);
            }
        });
    }

    // mDNS
    {
        let state = state.clone();
        tokio::spawn(async move { run_mdns(state).await });
    }

    // Manual device probes
    {
        let state = state.clone();
        tokio::spawn(async move {
            // Small initial delay to let servers start.
            tokio::time::sleep(Duration::from_secs(2)).await;
            loop {
                probe_manual_devices(&state).await;
                state.registry.emit_devices(&state);
                tokio::time::sleep(MANUAL_PROBE_INTERVAL).await;
            }
        });
    }

    // Receive loop (runs forever in this task)
    let mut buf = vec![0u8; 4096];
    loop {
        let (n, src) = match sock.recv_from(&mut buf).await {
            Ok(v) => v,
            Err(e) => {
                log::warn!("discovery recv error: {}", e);
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        let Ok(announce) = serde_json::from_slice::<Announce>(&buf[..n]) else {
            continue;
        };
        if announce.v != crate::protocol::PROTOCOL_VERSION || announce.app != "localdrop" {
            continue;
        }
        if announce.id == state.identity.fingerprint {
            continue;
        }
        let peer_port = if announce.port == 0 { port } else { announce.port };
        let addr = SocketAddr::new(src.ip(), peer_port);
        let was_new = state.registry.upsert(
            &announce.id,
            &announce.name,
            &announce.platform,
            &announce.version,
            addr,
            false,
        );
        if was_new {
            state.registry.emit_devices(&state);
            // Reply unicast so the peer learns about us immediately.
            let state2 = state.clone();
            let sock2 = sock.clone();
            tokio::spawn(async move {
                send_announce_to(&state2, &sock2, src, state2.port).await;
            });
        }
    }
}

async fn announce(state: &Arc<AppState>, sock: &UdpSocket, own_port: u16) {
    // Broadcast on our own port and on the default port so instances with
    // custom ports remain discoverable.
    let mut targets: Vec<std::net::SocketAddr> = Vec::new();
    let interfaces = crate::net::interfaces();
    for p in [own_port, crate::config::DEFAULT_PORT] {
        targets.push(SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::BROADCAST),
            p,
        ));
        for i in &interfaces {
            if let Ok(b) = i.broadcast.parse::<std::net::Ipv4Addr>() {
                let a = SocketAddr::new(std::net::IpAddr::V4(b), p);
                if !targets.contains(&a) {
                    targets.push(a);
                }
            }
        }
    }
    for t in targets {
        send_announce_to(state, sock, t, own_port).await;
    }
}

async fn send_announce_to(state: &Arc<AppState>, sock: &UdpSocket, target: SocketAddr, own_port: u16) {
    let payload = build_announce(state, own_port);
    if let Err(e) = sock.send_to(&payload, target).await {
        log::debug!("announce to {} failed: {}", target, e);
    }
}

fn build_announce(state: &Arc<AppState>, port: u16) -> Vec<u8> {
    let cfg = state.config.read().unwrap();
    let a = Announce {
        v: crate::protocol::PROTOCOL_VERSION,
        app: "localdrop".into(),
        id: state.identity.fingerprint.clone(),
        name: cfg.device_name.clone(),
        platform: "windows".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        port,
    };
    serde_json::to_vec(&a).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// mDNS
// ---------------------------------------------------------------------------

async fn run_mdns(state: Arc<AppState>) {
    let service_type = "_localdrop._tcp.local.";
    let daemon = match mdns_sd::ServiceDaemon::new() {
        Ok(d) => d,
        Err(e) => {
            log::warn!("mDNS daemon unavailable: {}", e);
            return;
        }
    };

    // Register our service
    let registered = {
        let cfg = state.config.read().unwrap();
        let ip = crate::net::local_ipv4s()
            .first()
            .copied()
            .unwrap_or(std::net::Ipv4Addr::LOCALHOST);
        let instance = state.identity.fingerprint[..16.min(state.identity.fingerprint.len())].to_string();
        let host_name = format!(
            "localdrop-{}.local.",
            &state.identity.fingerprint[..8.min(state.identity.fingerprint.len())]
        );
        let mut txt = HashMap::new();
        txt.insert("id".to_string(), state.identity.fingerprint.clone());
        txt.insert("name".to_string(), cfg.device_name.clone());
        txt.insert("platform".to_string(), "windows".to_string());
        txt.insert("version".to_string(), env!("CARGO_PKG_VERSION").into());
        let ip = std::net::IpAddr::V4(ip);
        let info = mdns_sd::ServiceInfo::new(
            service_type,
            &instance,
            &host_name,
            ip,
            state.port,
            Some(txt),
        );
        match info {
            Ok(info) => match daemon.register(info) {
                Ok(_) => true,
                Err(e) => {
                    log::warn!("mDNS register failed: {}", e);
                    false
                }
            },
            Err(e) => {
                log::warn!("mDNS service info invalid: {}", e);
                false
            }
        }
    };
    if registered {
        state.mdns_running.store(true, Ordering::Relaxed);
        log::info!("mDNS service registered as {}{}", state.identity.fingerprint[..16.min(64)].to_string(), "");
    }

    // Browse for peers
    let receiver = match daemon.browse(service_type) {
        Ok(r) => r,
        Err(e) => {
            log::warn!("mDNS browse failed: {}", e);
            return;
        }
    };

    while let Ok(event) = receiver.recv_async().await {
        match event {
            mdns_sd::ServiceEvent::ServiceResolved(info) => {
                let id = info
                    .get_property_val_str("id")
                    .map(|s| s.to_string())
                    .or_else(|| info.get_fullname().split('.').next().map(|s| s.to_string()))
                    .unwrap_or_default();
                if id.is_empty() || id == state.identity.fingerprint {
                    continue;
                }
                let name = info
                    .get_property_val_str("name")
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "LocalDrop device".into());
                let platform = info
                    .get_property_val_str("platform")
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "unknown".into());
                let version = info
                    .get_property_val_str("version")
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let port = info.get_port();
                let addr = info
                    .get_addresses()
                    .iter()
                    .find(|a| a.is_ipv4())
                    .or_else(|| info.get_addresses().iter().next());
                if let Some(ip) = addr {
                    let sa = SocketAddr::new(*ip, port);
                    state
                        .registry
                        .upsert(&id, &name, &platform, &version, sa, false);
                    state.registry.emit_devices(&state);
                }
            }
            mdns_sd::ServiceEvent::ServiceRemoved(_, fullname) => {
                // Instance names carry the fingerprint prefix.
                let instance = fullname.split('.').next().unwrap_or("");
                let map = state.registry.devices.read().unwrap();
                if let Some((id, _)) = map.iter().find(|(_, r)| r.id.starts_with(instance)) {
                    let id = id.clone();
                    drop(map);
                    state.registry.set_offline(&id);
                    state.registry.emit_devices(&state);
                }
            }
            _ => {}
        }
    }
}

/// Re-registers the mDNS service (called after the device name changes).
pub fn refresh_mdns(state: &Arc<AppState>) {
    // mDNS daemon lives inside run_mdns's task; restarting it is the
    // simplest reliable way to update TXT records.
    // The daemon is cheap to recreate; we spawn a dedicated re-registration.
    let state = state.clone();
    std::thread::spawn(move || {
        // Best effort: re-register with the new name.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(rt) = rt {
            rt.block_on(async move {
                let service_type = "_localdrop._tcp.local.";
                if let Ok(daemon) = mdns_sd::ServiceDaemon::new() {
                    let cfg = state.config.read().unwrap();
                    let ip = crate::net::local_ipv4s()
                        .first()
                        .copied()
                        .unwrap_or(std::net::Ipv4Addr::LOCALHOST);
                    let instance = state.identity.fingerprint[..16].to_string();
                    let host_name = format!("localdrop-{}.local.", &state.identity.fingerprint[..8]);
                    let mut txt = HashMap::new();
                    txt.insert("id".to_string(), state.identity.fingerprint.clone());
                    txt.insert("name".to_string(), cfg.device_name.clone());
                    txt.insert("platform".to_string(), "windows".into());
                    txt.insert("version".to_string(), env!("CARGO_PKG_VERSION").into());
                    if let Ok(info) = mdns_sd::ServiceInfo::new(
                        service_type,
                        &instance,
                        &host_name,
                        std::net::IpAddr::V4(ip),
                        state.port,
                        Some(txt),
                    ) {
                        let _ = daemon.register(info);
                    }
                }
            });
        }
    });
}

// ---------------------------------------------------------------------------
// Manual devices
// ---------------------------------------------------------------------------

async fn probe_manual_devices(state: &Arc<AppState>) {
    let manual = state.config.read().unwrap().manual_devices.clone();
    for m in manual {
        let addr = match resolve_host(&m.host, m.port) {
            Some(a) => a,
            None => {
                // Keep any known record but mark offline.
                if let Some(fp) = &m.fingerprint {
                    state.registry.set_offline(fp);
                }
                continue;
            }
        };
        let probed = crate::handshake::probe(state.clone(), addr).await;
        match probed {
            Ok(peer) => {
                let fingerprint = peer.fingerprint.clone();
                state.registry.upsert(
                    &peer.fingerprint,
                    &peer.name,
                    &peer.platform,
                    &peer.version,
                    addr,
                    true,
                );
                // Keep the config entry in sync with the real fingerprint.
                {
                    let mut cfg = state.config.write().unwrap();
                    cfg.upsert_manual(&m.host, m.port, Some(peer.name.clone()), Some(fingerprint));
                    cfg.save(&state.config_dir);
                }
            }
            Err(e) => {
                log::debug!("manual probe {} failed: {}", addr, e);
                if let Some(fp) = &m.fingerprint {
                    state.registry.set_offline(fp);
                }
            }
        }
    }
}

/// Resolves a host string ("192.168.1.5", "mypc") to a SocketAddr.
pub fn resolve_host(host: &str, port: u16) -> Option<SocketAddr> {
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return Some(SocketAddr::new(ip, port));
    }
    let target = format!("{}:{}", host, port);
    target
        .to_socket_addrs()
        .ok()?
        .find(|a| a.is_ipv4())
        .or_else(|| target.to_socket_addrs().ok().and_then(|mut i| i.next()))
}
