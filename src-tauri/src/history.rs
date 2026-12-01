//! Transfer history, persisted to `history.json`.

use crate::views::{HistoryEntry, HistoryFile};
use std::path::PathBuf;

pub struct HistoryStore {
    path: PathBuf,
    entries: Vec<HistoryEntry>,
}

impl HistoryStore {
    pub fn load(path: PathBuf) -> HistoryStore {
        let entries = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Vec<HistoryEntry>>(&t).ok())
            .unwrap_or_default();
        HistoryStore { path, entries }
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.entries) {
            if let Some(parent) = self.path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&self.path, json);
        }
    }

    /// Adds an entry (most recent first), capping history at 500 items.
    pub fn add(&mut self, entry: HistoryEntry) {
        self.entries.insert(0, entry);
        self.entries.truncate(500);
        self.save();
    }

    #[allow(dead_code)]
    pub fn update_status(&mut self, id: &str, status: &str, error: Option<String>) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.status = status.to_string();
            e.error = error;
            e.finished_at = crate::util::now_ms();
            self.save();
        }
    }

    pub fn list(&self) -> Vec<HistoryEntry> {
        self.entries.clone()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.save();
    }
}

/// Convenience builder used by sessions when a transfer finishes.
pub fn entry_for(
    handle: &crate::transfer::TransferHandle,
    status: &str,
    error: Option<String>,
) -> HistoryEntry {
    let v = handle.snapshot();
    HistoryEntry {
        id: v.id,
        direction: v.direction,
        peer_id: v.peer_id,
        peer_name: v.peer_name,
        files: v
            .files
            .iter()
            .map(|f| HistoryFile {
                name: f.name.clone(),
                size: f.size,
            })
            .collect(),
        total_size: v.total_size,
        total_count: v.files.len() as u64,
        status: status.to_string(),
        started_at: v.started_at,
        finished_at: crate::util::now_ms(),
        error,
    }
}
