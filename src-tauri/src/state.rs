//! Shared application state (framework independent so integration tests
//! can drive full node-to-node scenarios without Tauri).

use crate::config::{Config, TrustedDevice};
use crate::events::Emitter;
use crate::history::HistoryStore;
use crate::identity::Identity;
use crate::transfer::{GlobalStats, TokenBucket, TransferManager};
use crate::views::StatsView;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;
use tokio::sync::oneshot;

pub struct IncomingDecision {
    pub accepted: bool,
    pub destination: Option<String>,
}

pub struct PairingDecision {
    /// None = cancelled by the user.
    pub pin: Option<String>,
}

pub struct AppState {
    pub identity: Identity,
    pub config: RwLock<Config>,
    pub config_dir: PathBuf,
    pub emitter: Arc<dyn Emitter>,
    pub registry: crate::discovery::DeviceRegistry,
    pub transfers: TransferManager,
    pub history: Mutex<HistoryStore>,
    pub stats: Mutex<GlobalStats>,
    pub limiter: tokio::sync::Mutex<TokenBucket>,
    /// Effective TCP + UDP discovery port (config port or CLI override).
    pub port: u16,
    pub server_running: AtomicBool,
    pub discovery_running: AtomicBool,
    pub mdns_running: AtomicBool,
    pub app_start: Instant,
    /// transfer_id -> UI decision channel for incoming requests.
    pub pending_incoming: Mutex<HashMap<String, oneshot::Sender<IncomingDecision>>>,
    /// pairing_id -> UI decision channel for PIN entry.
    pub pending_pairings: Mutex<HashMap<String, oneshot::Sender<PairingDecision>>>,
    /// pairing_id -> cancel channel for initiator-side pairing sessions.
    pub pairing_cancels: Mutex<HashMap<String, tokio::sync::mpsc::UnboundedSender<()>>>,
    /// transfer_id -> persisted metadata for interrupted incoming transfers
    /// (survives the connection so senders can resume).
    pub incoming_metas: Mutex<HashMap<String, PathBuf>>,
}

impl AppState {
    pub fn trusted(&self, fingerprint: &str) -> Option<TrustedDevice> {
        self.config
            .read()
            .unwrap()
            .trusted_devices
            .iter()
            .find(|d| d.fingerprint == fingerprint)
            .cloned()
    }

    pub fn trust_peer(&self, fingerprint: &str, name: &str, platform: &str) {
        {
            let mut cfg = self.config.write().unwrap();
            cfg.trust(fingerprint, name, platform);
            cfg.save(&self.config_dir);
        }
        // Refresh device views so the trusted badge appears immediately.
        self.registry.emit_devices(self);
    }

    pub fn untrust_peer(&self, fingerprint: &str) -> bool {
        let removed = {
            let mut cfg = self.config.write().unwrap();
            let r = cfg.untrust(fingerprint);
            if r {
                cfg.save(&self.config_dir);
            }
            r
        };
        if removed {
            self.registry.emit_devices(self);
        }
        removed
    }

    pub fn device_name(&self) -> String {
        self.config.read().unwrap().device_name.clone()
    }

    pub fn download_dir(&self) -> PathBuf {
        PathBuf::from(&self.config.read().unwrap().download_dir)
    }

    /// Default save location for incoming transfers: the last folder the
    /// user picked (when remembering is enabled), else the configured
    /// download directory.
    pub fn default_save_dir(&self) -> String {
        let cfg = self.config.read().unwrap();
        match (&cfg.last_destination, cfg.remember_last_destination) {
            (Some(dir), true) if !dir.trim().is_empty() => dir.clone(),
            _ => cfg.download_dir.clone(),
        }
    }

    /// Remembers a user-picked destination when the setting is enabled.
    pub fn remember_destination(&self, dir: &str) {
        let mut cfg = self.config.write().unwrap();
        if !cfg.remember_last_destination {
            return;
        }
        if cfg.last_destination.as_deref() == Some(dir) {
            return; // unchanged, skip the disk write
        }
        cfg.last_destination = Some(dir.to_string());
        cfg.save(&self.config_dir);
    }

    pub fn register_incoming_decision(
        &self,
        transfer_id: &str,
        tx: oneshot::Sender<IncomingDecision>,
    ) {
        self.pending_incoming
            .lock()
            .unwrap()
            .insert(transfer_id.to_string(), tx);
    }

    pub fn register_pairing_decision(&self, pairing_id: &str, tx: oneshot::Sender<PairingDecision>) {
        self.pending_pairings
            .lock()
            .unwrap()
            .insert(pairing_id.to_string(), tx);
    }

    /// UI answered an incoming transfer request.
    pub fn respond_incoming(
        &self,
        transfer_id: &str,
        accepted: bool,
        destination: Option<String>,
    ) -> bool {
        if let Some(tx) = self.pending_incoming.lock().unwrap().remove(transfer_id) {
            let _ = tx.send(IncomingDecision {
                accepted,
                destination,
            });
            true
        } else {
            false
        }
    }

    /// UI answered a pairing prompt with a PIN (or cancelled when `pin` is None).
    pub fn respond_pairing(&self, pairing_id: &str, pin: Option<String>) -> bool {
        if let Some(tx) = self.pending_pairings.lock().unwrap().remove(pairing_id) {
            let _ = tx.send(PairingDecision { pin });
            true
        } else {
            false
        }
    }

    /// Registers a cancel channel for an initiator-side pairing session.
    pub fn register_pairing_cancel(
        &self,
        pairing_id: &str,
        tx: tokio::sync::mpsc::UnboundedSender<()>,
    ) {
        self.pairing_cancels
            .lock()
            .unwrap()
            .insert(pairing_id.to_string(), tx);
    }

    /// Removes all state for a pairing session.
    pub fn unregister_pairing(&self, pairing_id: &str) {
        self.pairing_cancels.lock().unwrap().remove(pairing_id);
        self.pending_pairings.lock().unwrap().remove(pairing_id);
    }

    /// Cancels a pairing session from either side (UI action).
    pub fn cancel_pairing(&self, pairing_id: &str) -> bool {
        let mut cancelled = false;
        if let Some(tx) = self.pairing_cancels.lock().unwrap().remove(pairing_id) {
            let _ = tx.send(());
            cancelled = true;
        }
        if let Some(tx) = self.pending_pairings.lock().unwrap().remove(pairing_id) {
            let _ = tx.send(PairingDecision { pin: None });
            cancelled = true;
        }
        cancelled
    }

    pub fn stats_view(&self) -> StatsView {
        // Take every field under ONE lock scope. Do not inline
        // `self.stats.lock().unwrap().x` in the StatsView literal: struct
        // field temporaries live until the end of the whole expression, so a
        // second inline lock of the same (non-reentrant) mutex deadlocks the
        // calling thread while still holding the first guard.
        let (send_speed, recv_speed, total_sent, total_received) = {
            let mut stats = self.stats.lock().unwrap();
            let (s, r) = stats.sample();
            (s, r, stats.total_sent, stats.total_received)
        };
        StatsView {
            total_sent,
            total_received,
            send_speed,
            recv_speed,
            uptime_secs: self.app_start.elapsed().as_secs_f64(),
            port: self.port,
            server_running: self.server_running.load(Ordering::Relaxed),
            discovery_running: self.discovery_running.load(Ordering::Relaxed),
            mdns_running: self.mdns_running.load(Ordering::Relaxed),
        }
    }
}

/// Builds a standalone node (used by tests; the app builds it in `lib.rs`).
pub fn build_node(
    config_dir: PathBuf,
    emitter: Arc<dyn Emitter>,
    port: u16,
) -> Result<Arc<AppState>, String> {
    let config = Config::load(&config_dir);
    let identity = Identity::load_or_create(&config_dir)?;
    let history = HistoryStore::load(config_dir.join("history.json"));
    let state = Arc::new(AppState {
        identity,
        config: RwLock::new(config),
        config_dir: config_dir.clone(),
        emitter,
        registry: crate::discovery::DeviceRegistry::new(),
        transfers: TransferManager::default(),
        history: Mutex::new(history),
        stats: Mutex::new(GlobalStats::default()),
        limiter: tokio::sync::Mutex::new(TokenBucket::new()),
        port,
        server_running: AtomicBool::new(false),
        discovery_running: AtomicBool::new(false),
        mdns_running: AtomicBool::new(false),
        app_start: Instant::now(),
        pending_incoming: Mutex::new(HashMap::new()),
        pending_pairings: Mutex::new(HashMap::new()),
        pairing_cancels: Mutex::new(HashMap::new()),
        incoming_metas: Mutex::new(HashMap::new()),
    });
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression test: `stats_view` used to inline two
    /// `self.stats.lock().unwrap()` calls in the StatsView struct literal.
    /// Struct-field temporaries live until the end of the whole expression,
    /// so the second lock deadlocked the calling thread while the first
    /// guard was still alive — hanging the stats ticker and, via the same
    /// mutex, the `get_stats` IPC command on the main thread (frozen UI).
    /// This test must complete quickly instead of deadlocking.
    #[test]
    fn stats_view_does_not_self_deadlock() {
        let state = build_node(
            std::env::temp_dir().join(format!("ld-stats-test-{}", std::process::id())),
            Arc::new(crate::events::ChannelEmitter {
                tx: std::sync::mpsc::channel().0,
            }),
            0,
        )
        .unwrap();

        // Call it many times on several threads; any surviving temp-guard
        // bug hangs one of these joins forever.
        let mut joins = Vec::new();
        for _ in 0..4 {
            let s = state.clone();
            joins.push(std::thread::spawn(move || {
                for _ in 0..200 {
                    let v = s.stats_view();
                    assert_eq!(v.port, 0);
                    assert!(v.uptime_secs >= 0.0);
                }
            }));
        }
        for j in joins {
            j.join().expect("stats_view worker panicked");
        }
    }

    /// Remembering a picked destination makes it the default for the next
    /// transfer; disabling the setting freezes the default at download_dir.
    #[test]
    fn remember_destination_toggle() {
        let state = build_node(
            std::env::temp_dir().join(format!("ld-dest-test-{}", std::process::id())),
            Arc::new(crate::events::ChannelEmitter {
                tx: std::sync::mpsc::channel().0,
            }),
            0,
        )
        .unwrap();

        let base = state.default_save_dir();
        state.remember_destination("D:\\SomeWhere");
        assert_eq!(state.default_save_dir(), "D:\\SomeWhere");

        // Setting off: picks are no longer remembered and the default
        // falls back to the configured download directory.
        state.config.write().unwrap().remember_last_destination = false;
        state.remember_destination("D:\\Other");
        assert_eq!(state.default_save_dir(), base);
    }
}
