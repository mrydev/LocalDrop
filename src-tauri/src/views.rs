//! Serializable view models shared between the backend and the React frontend.

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    /// Certificate fingerprint - stable device identity.
    pub id: String,
    pub name: String,
    pub platform: String,
    pub version: String,
    /// Known addresses as "ip:port" strings.
    pub addresses: Vec<String>,
    pub trusted: bool,
    pub online: bool,
    pub manual: bool,
    pub last_seen: u64,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FileProgressView {
    pub id: u32,
    /// Relative path as sent.
    pub name: String,
    pub size: u64,
    pub transferred: u64,
    /// pending | active | done | failed | skipped
    pub status: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TransferView {
    pub id: String,
    /// "in" | "out"
    pub direction: String,
    pub peer_id: String,
    pub peer_name: String,
    pub files: Vec<FileProgressView>,
    pub total_size: u64,
    pub total_transferred: u64,
    /// pending | connecting | pairing | waitingAccept | inProgress | paused |
    /// reconnecting | cancelling | completed | cancelled | rejected | failed
    pub status: String,
    /// Bytes per second (current, EMA).
    pub speed: f64,
    pub avg_speed: f64,
    pub eta_secs: f64,
    pub started_at: u64,
    pub finished_at: Option<u64>,
    pub destination: Option<String>,
    pub note: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct IncomingFileView {
    pub name: String,
    pub size: u64,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct IncomingRequestView {
    pub transfer_id: String,
    pub peer_id: String,
    pub peer_name: String,
    pub files: Vec<IncomingFileView>,
    pub total_size: u64,
    pub total_count: u64,
    pub note: Option<String>,
    pub expires_at: u64,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PairingEventView {
    pub pairing_id: String,
    /// show-pin | enter-pin | success | failed | cancelled
    pub phase: String,
    pub device_id: String,
    pub device_name: String,
    pub pin: Option<String>,
    pub code: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StatsView {
    pub total_sent: u64,
    pub total_received: u64,
    pub send_speed: f64,
    pub recv_speed: f64,
    pub uptime_secs: f64,
    pub port: u16,
    pub server_running: bool,
    pub discovery_running: bool,
    pub mdns_running: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceView {
    pub name: String,
    pub ip: String,
    pub netmask: String,
    pub broadcast: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NetworkInfoView {
    pub hostname: String,
    pub device_id: String,
    pub interfaces: Vec<InterfaceView>,
    pub port: u16,
    pub server_running: bool,
    pub mdns_running: bool,
    pub trusted_count: usize,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HistoryFile {
    pub name: String,
    pub size: u64,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    /// "in" | "out"
    pub direction: String,
    pub peer_id: String,
    pub peer_name: String,
    pub files: Vec<HistoryFile>,
    pub total_size: u64,
    pub total_count: u64,
    /// completed | cancelled | rejected | failed
    pub status: String,
    pub started_at: u64,
    pub finished_at: u64,
    pub error: Option<String>,
}
