//! Event plumbing between the async backend and the UI.
//!
//! The backend talks to the frontend exclusively through `Emitter`.
//! In the app this is backed by Tauri events; integration tests use a
//! channel-backed implementation.

use crate::views::{
    DeviceView, IncomingRequestView, PairingEventView, StatsView, TransferView,
};
use serde::Serialize;
use std::sync::mpsc as std_mpsc;

#[derive(Clone, Serialize, Debug)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum AppEvent {
    Devices {
        devices: Vec<DeviceView>,
    },
    Transfer {
        transfer: TransferView,
    },
    IncomingRequest {
        request: IncomingRequestView,
    },
    IncomingResolved {
        transfer_id: String,
        accepted: bool,
    },
    Pairing {
        pairing: PairingEventView,
    },
    Stats {
        stats: StatsView,
    },
    Toast {
        level: String,
        message: String,
    },
    /// OS-level notification (title + body). The Tauri emitter shows a real
    /// Windows notification; the frontend also receives the event.
    Notify {
        title: String,
        body: String,
    },
}

pub trait Emitter: Send + Sync {
    fn emit(&self, event: AppEvent);
}

/// Emitter used by the Tauri app: forwards to the webview via `app-event`.
pub struct TauriEmitter {
    pub app: tauri::AppHandle,
}

impl Emitter for TauriEmitter {
    fn emit(&self, event: AppEvent) {
        use tauri::Emitter as _;
        if let AppEvent::Notify { title, body } = &event {
            use tauri_plugin_notification::NotificationExt as _;
            let _ = self
                .app
                .notification()
                .builder()
                .title(title)
                .body(body)
                .show();
        }
        if let Err(e) = self.app.emit("app-event", &event) {
            log::warn!("failed to emit event: {}", e);
        }
    }
}

/// Channel-backed emitter for tests.
#[allow(dead_code)]
#[derive(Clone)]
pub struct ChannelEmitter {
    pub tx: std_mpsc::Sender<AppEvent>,
}

impl Emitter for ChannelEmitter {
    fn emit(&self, event: AppEvent) {
        let _ = self.tx.send(event);
    }
}
