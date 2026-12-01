//! Persisted application settings (`config.json` in the app config dir).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_PORT: u16 = 53310;

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TrustedDevice {
    pub fingerprint: String,
    pub name: String,
    pub platform: String,
    pub added_at: u64,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ManualDevice {
    pub host: String,
    pub port: u16,
    pub name: Option<String>,
    pub fingerprint: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub device_name: String,
    pub download_dir: String,
    /// Last folder the user picked when accepting an incoming transfer.
    /// Used as the default for the next transfer when
    /// `remember_last_destination` is on.
    #[serde(default)]
    pub last_destination: Option<String>,
    /// When true, picking a custom destination for an incoming transfer
    /// becomes the default for future transfers.
    #[serde(default = "default_true")]
    pub remember_last_destination: bool,
    /// "en" | "tr"
    pub language: String,
    /// "system" | "light" | "dark"
    pub theme: String,
    pub auto_accept_trusted: bool,
    /// 0 = unlimited, otherwise MB/s cap for outgoing transfers.
    pub speed_limit_mbps: u64,
    pub port: u16,
    pub start_with_windows: bool,
    pub close_to_tray: bool,
    pub notifications_enabled: bool,
    pub debug_logs: bool,
    pub trusted_devices: Vec<TrustedDevice>,
    pub manual_devices: Vec<ManualDevice>,
}

fn default_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        let hostname = hostname::get()
            .ok()
            .and_then(|h| h.into_string().ok())
            .unwrap_or_else(|| "LocalDrop Device".to_string());
        let downloads = dirs_home().unwrap_or_else(|| std::env::temp_dir().to_string_lossy().to_string());
        Config {
            device_name: hostname,
            download_dir: downloads,
            last_destination: None,
            remember_last_destination: true,
            language: "en".to_string(),
            theme: "system".to_string(),
            auto_accept_trusted: false,
            speed_limit_mbps: 0,
            port: DEFAULT_PORT,
            start_with_windows: false,
            close_to_tray: true,
            notifications_enabled: true,
            debug_logs: false,
            trusted_devices: Vec::new(),
            manual_devices: Vec::new(),
        }
    }
}

fn dirs_home() -> Option<String> {
    std::env::var("USERPROFILE").ok().map(|p| {
        let base = PathBuf::from(&p).join("Downloads").join("LocalDrop");
        base.to_string_lossy().to_string()
    })
}

impl Config {
    pub fn load(dir: &std::path::Path) -> Config {
        let path = dir.join("config.json");
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Config>(&text) {
                Ok(mut c) => {
                    // Sanitize fields that may be missing/invalid in old files.
                    if c.device_name.trim().is_empty() {
                        c.device_name = Config::default().device_name;
                    }
                    if c.download_dir.trim().is_empty() {
                        c.download_dir = Config::default().download_dir;
                    }
                    c
                }
                Err(e) => {
                    log::warn!("config.json is corrupt ({}), using defaults", e);
                    Config::default()
                }
            },
            Err(_) => {
                let c = Config::default();
                c.save(dir);
                c
            }
        }
    }

    pub fn save(&self, dir: &std::path::Path) {
        let path = dir.join("config.json");
        if let Ok(json) = serde_json::to_string_pretty(self) {
            if let Err(e) = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&path, json)) {
                log::error!("failed to save config: {}", e);
            }
        }
    }

    pub fn is_trusted(&self, fingerprint: &str) -> bool {
        self.trusted_devices.iter().any(|d| d.fingerprint == fingerprint)
    }

    pub fn trust(&mut self, fingerprint: &str, name: &str, platform: &str) {
        if !self.is_trusted(fingerprint) {
            self.trusted_devices.push(TrustedDevice {
                fingerprint: fingerprint.to_string(),
                name: name.to_string(),
                platform: platform.to_string(),
                added_at: crate::util::now_ms(),
            });
        }
    }

    pub fn untrust(&mut self, fingerprint: &str) -> bool {
        let before = self.trusted_devices.len();
        self.trusted_devices.retain(|d| d.fingerprint != fingerprint);
        before != self.trusted_devices.len()
    }

    pub fn upsert_manual(&mut self, host: &str, port: u16, name: Option<String>, fp: Option<String>) {
        self.manual_devices.retain(|d| !(d.host == host && d.port == port));
        self.manual_devices.push(ManualDevice {
            host: host.to_string(),
            port,
            name,
            fingerprint: fp,
        });
    }

    pub fn remove_manual(&mut self, host: &str, port: u16) -> bool {
        let before = self.manual_devices.len();
        self.manual_devices.retain(|d| !(d.host == host && d.port == port));
        before != self.manual_devices.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = Config::load(dir.path());
        c.device_name = "Test PC".into();
        c.language = "tr".into();
        c.trust("abc", "Other PC", "windows");
        c.save(dir.path());
        let c2 = Config::load(dir.path());
        assert_eq!(c2.device_name, "Test PC");
        assert_eq!(c2.language, "tr");
        assert!(c2.is_trusted("abc"));
        assert!(!c2.is_trusted("zzz"));
        let mut c3 = c2.clone();
        assert!(c3.untrust("abc"));
        assert!(!c3.untrust("abc"));
        assert!(c3.trusted_devices.is_empty());
    }
}
