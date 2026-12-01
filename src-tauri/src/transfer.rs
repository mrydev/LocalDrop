//! Transfer bookkeeping: shared state for every active transfer plus the
//! global transfer manager. Views are what the UI sees; sessions mutate them
//! under a lock and emit change events.

use crate::events::Emitter;
use crate::views::{FileProgressView, TransferView};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    In,
    Out,
}

impl Direction {
    pub fn as_str(&self) -> &'static str {
        match self {
            Direction::In => "in",
            Direction::Out => "out",
        }
    }
}

/// Commands the UI can send to a running session.
#[derive(Clone, Copy, Debug)]
pub enum Control {
    Pause,
    Resume,
    Cancel,
}

pub struct TransferHandle {
    #[allow(dead_code)]
    pub id: String,
    #[allow(dead_code)]
    pub direction: Direction,
    pub view: RwLock<TransferView>,
    pub control: Mutex<Option<tokio::sync::mpsc::UnboundedSender<Control>>>,
    /// Set once the session finished (terminal state reached).
    #[allow(dead_code)]
    pub finished: RwLock<bool>,
}

impl TransferHandle {
    pub fn snapshot(&self) -> TransferView {
        self.view.read().unwrap().clone()
    }

    pub fn set_status(&self, status: &str) {
        let mut v = self.view.write().unwrap();
        if v.status != status {
            v.status = status.to_string();
            if is_terminal(status) {
                v.finished_at = Some(crate::util::now_ms());
                v.speed = 0.0;
                v.eta_secs = 0.0;
                if v.avg_speed.is_finite() && v.avg_speed < 0.0 {
                    v.avg_speed = 0.0;
                }
            }
        }
    }

    pub fn send_control(&self, cmd: Control) -> bool {
        let guard = self.control.lock().unwrap();
        if let Some(tx) = guard.as_ref() {
            tx.send(cmd).is_ok()
        } else {
            false
        }
    }
}

pub fn is_terminal(status: &str) -> bool {
    matches!(
        status,
        "completed" | "cancelled" | "rejected" | "failed"
    )
}

pub struct TransferManager {
    map: RwLock<HashMap<String, Arc<TransferHandle>>>,
}

impl Default for TransferManager {
    fn default() -> Self {
        TransferManager {
            map: RwLock::new(HashMap::new()),
        }
    }
}

impl TransferManager {
    pub fn create(
        &self,
        id: String,
        direction: Direction,
        peer_id: String,
        peer_name: String,
        files: Vec<(u32, String, u64)>,
        note: Option<String>,
        destination: Option<String>,
    ) -> Arc<TransferHandle> {
        let files: Vec<FileProgressView> = files
            .into_iter()
            .map(|(id, name, size)| FileProgressView {
                id,
                name,
                size,
                transferred: 0,
                status: "pending".into(),
            })
            .collect();
        let total_size: u64 = files.iter().map(|f| f.size).sum();
        let view = TransferView {
            id: id.clone(),
            direction: direction.as_str().to_string(),
            peer_id,
            peer_name,
            total_size,
            total_transferred: 0,
            files,
            status: "pending".into(),
            speed: 0.0,
            avg_speed: 0.0,
            eta_secs: 0.0,
            started_at: crate::util::now_ms(),
            finished_at: None,
            destination,
            note,
            error: None,
        };
        let handle = Arc::new(TransferHandle {
            id: id.clone(),
            direction,
            view: RwLock::new(view),
            control: Mutex::new(None),
            finished: RwLock::new(false),
        });
        self.map.write().unwrap().insert(id, handle.clone());
        handle
    }

    pub fn get(&self, id: &str) -> Option<Arc<TransferHandle>> {
        self.map.read().unwrap().get(id).cloned()
    }

    pub fn list(&self) -> Vec<TransferView> {
        let map = self.map.read().unwrap();
        let mut out: Vec<TransferView> = map.values().map(|h| h.snapshot()).collect();
        out.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        out
    }

    pub fn remove_terminal(&self) -> usize {
        let mut map = self.map.write().unwrap();
        let before = map.len();
        map.retain(|_, h| {
            let v = h.view.read().unwrap();
            !is_terminal(&v.status)
        });
        before - map.len()
    }

    #[allow(dead_code)]
    pub fn active_count(&self) -> usize {
        self.map
            .read()
            .unwrap()
            .values()
            .filter(|h| !is_terminal(&h.view.read().unwrap().status))
            .count()
    }
}

/// Emits a transfer snapshot to the UI.
pub fn emit_transfer(emitter: &dyn Emitter, handle: &TransferHandle) {
    emitter.emit(crate::events::AppEvent::Transfer { transfer: handle.snapshot() });
}

// ---------------------------------------------------------------------------
// Speed tracking (exponentially smoothed)
// ---------------------------------------------------------------------------

pub struct SpeedTracker {
    last_bytes: u64,
    last_time: Option<Instant>,
    pub ema: f64,
}

impl Default for SpeedTracker {
    fn default() -> Self {
        SpeedTracker {
            last_bytes: 0,
            last_time: None,
            ema: 0.0,
        }
    }
}

impl SpeedTracker {
    /// Feeds a cumulative byte counter; returns the smoothed speed in bytes/s.
    pub fn sample(&mut self, total_bytes: u64) -> f64 {
        let now = Instant::now();
        match self.last_time {
            None => {
                self.last_bytes = total_bytes;
                self.last_time = Some(now);
                self.ema
            }
            Some(t) => {
                let dt = now.duration_since(t).as_secs_f64();
                if dt < 0.05 {
                    return self.ema;
                }
                let delta = total_bytes.saturating_sub(self.last_bytes);
                let inst = delta as f64 / dt;
                // EMA with ~1s time constant
                let alpha = 1.0 - (-dt).exp();
                self.ema = if self.ema == 0.0 {
                    inst
                } else {
                    self.ema + alpha * (inst - self.ema)
                };
                self.last_bytes = total_bytes;
                self.last_time = Some(now);
                self.ema
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Global rate limiter (token bucket, shared by all outgoing sessions)
// ---------------------------------------------------------------------------

pub struct TokenBucket {
    pub rate: f64, // bytes per second; 0 = unlimited
    tokens: f64,
    last: Instant,
}

impl TokenBucket {
    pub fn new() -> Self {
        TokenBucket {
            rate: 0.0,
            tokens: 0.0,
            last: Instant::now(),
        }
    }

    /// Blocks until `bytes` may be sent. Honors a rate of `mbps` MB/s.
    pub async fn acquire(&mut self, bytes: usize, mbps: u64) {
        let new_rate = if mbps == 0 {
            0.0
        } else {
            mbps as f64 * 1024.0 * 1024.0
        };
        if new_rate != self.rate {
            self.rate = new_rate;
            self.tokens = self.tokens.min(self.rate * 2.0);
        }
        if self.rate <= 0.0 {
            return;
        }
        loop {
            let now = Instant::now();
            let elapsed = now.duration_since(self.last).as_secs_f64();
            self.last = now;
            self.tokens = (self.tokens + elapsed * self.rate).min(self.rate * 2.0);
            if self.tokens >= bytes as f64 {
                self.tokens -= bytes as f64;
                return;
            }
            let deficit = bytes as f64 - self.tokens;
            let wait_ms = ((deficit / self.rate) * 1000.0).ceil() as u64;
            tokio::time::sleep(Duration::from_millis(wait_ms.max(1).min(500))).await;
        }
    }
}

impl Default for TokenBucket {
    fn default() -> Self {
        Self::new()
    }
}

/// Global counters for the dashboard.
pub struct GlobalStats {
    pub total_sent: u64,
    pub total_received: u64,
    sent_tracker: SpeedTracker,
    recv_tracker: SpeedTracker,
}

impl Default for GlobalStats {
    fn default() -> Self {
        GlobalStats {
            total_sent: 0,
            total_received: 0,
            sent_tracker: SpeedTracker::default(),
            recv_tracker: SpeedTracker::default(),
        }
    }
}

impl GlobalStats {
    pub fn add_sent(&mut self, n: u64) {
        self.total_sent += n;
    }
    pub fn add_received(&mut self, n: u64) {
        self.total_received += n;
    }
    pub fn sample(&mut self) -> (f64, f64) {
        (
            self.sent_tracker.sample(self.total_sent),
            self.recv_tracker.sample(self.total_received),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manager_lifecycle() {
        let m = TransferManager::default();
        let h = m.create(
            "t1".into(),
            Direction::Out,
            "peer".into(),
            "Peer".into(),
            vec![(1, "a.txt".into(), 100), (2, "b.txt".into(), 200)],
            None,
            None,
        );
        assert_eq!(m.list().len(), 1);
        assert_eq!(h.snapshot().total_size, 300);
        h.set_status("inProgress");
        assert_eq!(m.active_count(), 1);
        h.set_status("completed");
        assert_eq!(m.active_count(), 0);
        assert!(h.snapshot().finished_at.is_some());
        assert_eq!(m.remove_terminal(), 1);
        assert!(m.list().is_empty());
    }

    #[tokio::test]
    async fn token_bucket_unlimited() {
        let mut tb = TokenBucket::new();
        let t0 = Instant::now();
        tb.acquire(1024 * 1024, 0).await;
        tb.acquire(1024 * 1024, 0).await;
        assert!(t0.elapsed() < Duration::from_millis(100));
    }

    #[tokio::test]
    async fn token_bucket_limits() {
        let mut tb = TokenBucket::new();
        let t0 = Instant::now();
        // ~1 MB at 8 MB/s should take about 125ms
        tb.acquire(1024 * 1024, 8).await;
        let dt = t0.elapsed();
        assert!(dt >= Duration::from_millis(80), "too fast: {:?}", dt);
        assert!(dt < Duration::from_secs(2), "too slow: {:?}", dt);
    }
}
