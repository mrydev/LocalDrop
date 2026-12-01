//! End-to-end integration tests: two full LocalDrop nodes (TLS, pairing,
//! transfer protocol) talking to each other over loopback. These exercise
//! the real network stack without any mocks.

use localdrop_lib::events::{AppEvent, ChannelEmitter};
use localdrop_lib::sender::{prepare_files, run_outgoing, OutgoingSpec};
use localdrop_lib::state::{build_node, AppState};
use localdrop_lib::transfer::Control;
use localdrop_lib::views::TransferView;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Node {
    state: Arc<AppState>,
    port: u16,
    log: Arc<EventLog>,
    _dir: tempfile::TempDir,
}

/// History-preserving event log: a pump thread records every event so test
/// assertions never lose events by consuming them.
struct EventLog {
    events: std::sync::Mutex<Vec<AppEvent>>,
}

impl EventLog {
    fn push(&self, ev: AppEvent) {
        self.events.lock().unwrap().push(ev);
    }

    fn wait(&self, pred: impl Fn(&AppEvent) -> bool, what: &str) -> AppEvent {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            {
                let events = self.events.lock().unwrap();
                if let Some(ev) = events.iter().rev().find(|e| pred(e)) {
                    return ev.clone();
                }
            }
            if Instant::now() >= deadline {
                panic!("timeout waiting for {}", what);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn latest_transfer(&self, id: &str) -> Option<TransferView> {
        let events = self.events.lock().unwrap();
        events.iter().rev().find_map(|e| match e {
            AppEvent::Transfer { transfer: t } if t.id == id => Some(t.clone()),
            _ => None,
        })
    }

    fn dump(&self) -> String {
        let events = self.events.lock().unwrap();
        events
            .iter()
            .map(|e| format!("{:?}", e))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Node {
    fn download_dir(&self) -> std::path::PathBuf {
        std::path::PathBuf::from(&self.state.config.read().unwrap().download_dir)
    }
}

fn start_node(name: &str) -> Node {
    let dir = tempfile::tempdir().expect("tempdir");
    let (tx, rx) = std::sync::mpsc::channel();
    let emitter: Arc<ChannelEmitter> = Arc::new(ChannelEmitter { tx });
    // Reserve the TCP port atomically: bind now and hand the bound listener
    // to the server, so no other node can grab the port in between.
    let std_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind :0");
    std_listener.set_nonblocking(true).expect("nonblocking");
    let port = std_listener.local_addr().expect("addr").port();

    let state = build_node(dir.path().to_path_buf(), emitter, port).expect("node");
    {
        let mut cfg = state.config.write().unwrap();
        cfg.device_name = name.to_string();
        cfg.download_dir = dir.path().join("downloads").to_string_lossy().to_string();
        std::fs::create_dir_all(&cfg.download_dir).expect("create downloads");
        cfg.save(dir.path());
    }
    // Event pump: records everything into the log.
    let log = Arc::new(EventLog {
        events: std::sync::Mutex::new(Vec::new()),
    });
    {
        let log = log.clone();
        std::thread::spawn(move || {
            while let Ok(ev) = rx.recv() {
                log.push(ev);
            }
        });
    }
    let node = Node {
        state: state.clone(),
        port,
        log,
        _dir: dir,
    };
    let listener = tokio::net::TcpListener::from_std(std_listener).expect("tokio listener");
    tokio::spawn(localdrop_lib::server::run_server_on(state, listener));
    node
}

fn wait_status(log: &EventLog, id: &str, status: &str) -> TransferView {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(t) = log.latest_transfer(id) {
            if t.status == status {
                return t;
            }
            if ["failed", "rejected", "cancelled", "completed"].contains(&t.status.as_str()) {
                panic!(
                    "transfer reached {} while waiting for {}\n--- events:\n{}",
                    t.status,
                    status,
                    log.dump()
                );
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for status {}\n--- events:\n{}",
                status,
                log.dump()
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn make_spec(b: &Node, files: Vec<localdrop_lib::sender::PreparedFile>) -> OutgoingSpec {    OutgoingSpec {
        peer_id: String::new(),
        peer_name: "B".to_string(),
        addr: SocketAddr::from(([127, 0, 0, 1], b.port)),
        files,
        note: None,
        force_resume: false,
    }
}

/// Drives the full pairing dance: reads the PIN shown on `a` (exactly what
/// the human user does) and types it into `b`.
fn complete_pairing(a: &Node, b: &Node) {
    let show = a
        .log
        .wait(|e| matches!(e, AppEvent::Pairing { pairing: p } if p.phase == "show-pin"), "A show-pin");
    let pin = match show {
        AppEvent::Pairing { pairing: p } => p.pin.expect("pin"),
        _ => unreachable!(),
    };
    let enter = b
        .log
        .wait(|e| matches!(e, AppEvent::Pairing { pairing: p } if p.phase == "enter-pin"), "B enter-pin");
    let pairing_id = match enter {
        AppEvent::Pairing { pairing: p } => p.pairing_id,
        _ => unreachable!(),
    };
    assert!(b.state.respond_pairing(&pairing_id, Some(pin)));
    a.log
        .wait(|e| matches!(e, AppEvent::Pairing { pairing: p } if p.phase == "success"), "A pairing success");
    b.log
        .wait(|e| matches!(e, AppEvent::Pairing { pairing: p } if p.phase == "success"), "B pairing success");
    // Both sides must now trust each other.
    assert!(a.state.trusted(&b.state.identity.fingerprint).is_some());
    assert!(b.state.trusted(&a.state.identity.fingerprint).is_some());
}

fn write_random_file(path: &std::path::Path, size: usize) {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let mut f = std::fs::File::create(path).unwrap();
    // Deterministic pseudo-random content.
    let mut seed: u64 = 0x9E3779B97F4A7C15;
    let mut remaining = size;
    let mut buf = Vec::with_capacity(64 * 1024);
    while remaining > 0 {
        buf.clear();
        let n = remaining.min(64 * 1024);
        for _ in 0..n {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            buf.push((seed >> 33) as u8);
        }
        f.write_all(&buf).unwrap();
        remaining -= n;
    }
}

fn assert_same_file(a: &std::path::Path, b: &std::path::Path) {
    let (x, y) = (std::fs::read(a).unwrap(), std::fs::read(b).unwrap());
    assert_eq!(x.len(), y.len(), "size mismatch for {:?} vs {:?}", a, b);
    assert_eq!(
        localdrop_lib::util::sha256_hex(&x),
        localdrop_lib::util::sha256_hex(&y),
        "content mismatch for {:?} vs {:?}",
        a,
        b
    );
}

fn wait_progressing(a: &Node, tid: &str, min_bytes: u64) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(t) = a.log.latest_transfer(tid) {
            if t.status == "inProgress" && t.total_transferred > min_bytes {
                return;
            }
            if ["failed", "rejected", "cancelled", "completed"].contains(&t.status.as_str()) {
                panic!("transfer finished before it could be interrupted: {}", t.status);
            }
        }
        assert!(Instant::now() < deadline, "transfer never started");
        std::thread::sleep(Duration::from_millis(5));
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

/// Full happy path: pairing on first contact, multi-file transfer with a
/// nested folder, SHA-256 verification, history + stats on both sides.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_transfer_with_pairing() {
    let a = start_node("Node A");
    let b = start_node("Node B");

    let src = a._dir.path().join("src");
    write_random_file(&src.join("hello.txt"), 1_000);
    write_random_file(&src.join("folder/sub/nested.bin"), 3_000_000);
    write_random_file(&src.join("folder/zz big file.dat"), 5_000_000);

    let files = prepare_files(&[src.to_str().unwrap().to_string()]).unwrap();
    assert_eq!(files.len(), 3);
    // Folder structure must be preserved.
    assert!(files.iter().any(|f| f.rel == "folder/sub/nested.bin"));

    let spec = make_spec(&b, files);
    let tid = uuid::Uuid::new_v4().to_string();
    let task = tokio::spawn(run_outgoing(a.state.clone(), spec, tid.clone()));

    // Neither node trusts the other: pairing runs first.
    complete_pairing(&a, &b);

    // B must prompt for acceptance (auto-accept is off by default).
    let req = b
        .log
        .wait(|e| matches!(e, AppEvent::IncomingRequest { .. }), "B incoming request");
    let req = match req {
        AppEvent::IncomingRequest { request: r } => r,
        _ => unreachable!(),
    };
    assert_eq!(req.peer_name, "Node A");
    assert_eq!(req.total_count, 3);
    assert!(b.state.respond_incoming(&req.transfer_id, true, None));

    // Both sides must reach "completed".
    wait_status(&b.log, &req.transfer_id, "completed");
    wait_status(&a.log, &tid, "completed");
    task.await.unwrap();

    // Files must match byte-for-byte (also implies SHA-256 equality).
    let dest = b.download_dir();
    assert_same_file(&src.join("hello.txt"), &dest.join("hello.txt"));
    assert_same_file(&src.join("folder/sub/nested.bin"), &dest.join("folder/sub/nested.bin"));
    assert_same_file(&src.join("folder/zz big file.dat"), &dest.join("folder/zz big file.dat"));

    // No leftover partial files.
    assert!(!dest.join("hello.txt.localdrop-part").exists());

    // Both sides recorded history.
    assert_eq!(a.state.history.lock().unwrap().list().len(), 1);
    assert_eq!(b.state.history.lock().unwrap().list().len(), 1);

    // Global stats recorded the traffic.
    assert!(a.state.stats.lock().unwrap().total_sent > 8_000_000);
    assert!(b.state.stats.lock().unwrap().total_received > 8_000_000);
}

/// Unpaired sender is rejected with "pairing-required", pairing happens
/// automatically, and the request is retried.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reject_from_unpaired_then_pair_and_retry() {
    let a = start_node("Node A");
    let b = start_node("Node B");

    let src = a._dir.path().join("p.txt");
    write_random_file(&src, 5_000);

    // A already trusts B (simulates one-sided knowledge): the request is
    // sent directly, B rejects with pairing-required, A pairs and retries.
    b.state.config.write().unwrap().auto_accept_trusted = true; // after pairing, accept without prompting
    a.state.trust_peer(&b.state.identity.fingerprint, "Node B", "windows");

    let files = prepare_files(&[src.to_str().unwrap().to_string()]).unwrap();
    let spec = make_spec(&b, files);
    let tid = uuid::Uuid::new_v4().to_string();
    let task = tokio::spawn(run_outgoing(a.state.clone(), spec, tid.clone()));

    // A's pairing initiator kicks in after B's rejection.
    let show = a
        .log
        .wait(|e| matches!(e, AppEvent::Pairing { pairing: p } if p.phase == "show-pin"), "A show-pin (retry path)");
    let pin = match show {
        AppEvent::Pairing { pairing: p } => p.pin.expect("pin"),
        _ => unreachable!(),
    };
    let enter = b
        .log
        .wait(|e| matches!(e, AppEvent::Pairing { pairing: p } if p.phase == "enter-pin"), "B enter-pin (retry path)");
    let pairing_id = match enter {
        AppEvent::Pairing { pairing: p } => p.pairing_id,
        _ => unreachable!(),
    };
    assert!(b.state.respond_pairing(&pairing_id, Some(pin)));

    // With auto-accept enabled, the retried request completes silently.
    wait_status(&a.log, &tid, "completed");
    wait_status(&b.log, &tid, "completed");
    task.await.unwrap();

    let dest = b.download_dir();
    assert_same_file(&src, &dest.join("p.txt"));
}

/// Pause and resume mid-transfer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_and_resume() {
    let a = start_node("Node A");
    let b = start_node("Node B");
    a.state.trust_peer(&b.state.identity.fingerprint, "Node B", "windows");
    b.state.trust_peer(&a.state.identity.fingerprint, "Node A", "windows");
    b.state.config.write().unwrap().auto_accept_trusted = true;
    // Throttle so the pause reliably lands mid-transfer.
    a.state.config.write().unwrap().speed_limit_mbps = 8;

    let src = a._dir.path().join("big.bin");
    write_random_file(&src, 24_000_000);

    let files = prepare_files(&[src.to_str().unwrap().to_string()]).unwrap();
    let spec = make_spec(&b, files);
    let tid = uuid::Uuid::new_v4().to_string();
    let task = tokio::spawn(run_outgoing(a.state.clone(), spec, tid.clone()));

    wait_progressing(&a, &tid, 500_000);
    let handle = a.state.transfers.get(&tid).expect("handle");
    assert!(handle.send_control(Control::Pause));
    let t1 = wait_status(&a.log, &tid, "paused");

    // Verify progress is frozen while paused.
    std::thread::sleep(Duration::from_millis(400));
    let t2 = a.log.latest_transfer(&tid).unwrap_or(t1.clone());
    assert_eq!(t1.total_transferred, t2.total_transferred, "progress moved while paused");

    assert!(handle.send_control(Control::Resume));
    wait_status(&a.log, &tid, "completed");
    wait_status(&b.log, &tid, "completed");
    task.await.unwrap();
    assert_same_file(&src, &b.download_dir().join("big.bin"));
}

/// Cancel from the sender side mid-transfer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancel_from_sender() {
    let a = start_node("Node A");
    let b = start_node("Node B");
    a.state.trust_peer(&b.state.identity.fingerprint, "Node B", "windows");
    b.state.trust_peer(&a.state.identity.fingerprint, "Node A", "windows");
    b.state.config.write().unwrap().auto_accept_trusted = true;
    a.state.config.write().unwrap().speed_limit_mbps = 8;

    let src = a._dir.path().join("cancel.bin");
    write_random_file(&src, 24_000_000);

    let files = prepare_files(&[src.to_str().unwrap().to_string()]).unwrap();
    let spec = make_spec(&b, files);
    let tid = uuid::Uuid::new_v4().to_string();
    let task = tokio::spawn(run_outgoing(a.state.clone(), spec, tid.clone()));

    wait_progressing(&a, &tid, 500_000);
    let handle = a.state.transfers.get(&tid).expect("handle");
    assert!(handle.send_control(Control::Cancel));
    wait_status(&a.log, &tid, "cancelled");
    wait_status(&b.log, &tid, "cancelled");
    task.await.unwrap();

    // Receiver must clean up partial files.
    std::thread::sleep(Duration::from_millis(300));
    let dest = b.download_dir();
    let parts: Vec<_> = std::fs::read_dir(&dest)
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(parts.is_empty(), "partial files were not cleaned up: {:?}", parts);
}

/// Network interruption mid-transfer: the receiver keeps partial state and
/// the sender resumes from the receiver's byte offsets, verifying the
/// SHA-256 across the resume boundary.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn interrupted_transfer_resumes() {
    let a = start_node("Node A");
    let b = start_node("Node B");
    a.state.trust_peer(&b.state.identity.fingerprint, "Node B", "windows");
    b.state.trust_peer(&a.state.identity.fingerprint, "Node A", "windows");
    b.state.config.write().unwrap().auto_accept_trusted = true;
    // Throttle the sender so the interruption lands mid-file.
    a.state.config.write().unwrap().speed_limit_mbps = 6;

    let src = a._dir.path().join("resume.bin");
    write_random_file(&src, 12_000_000);

    let files = prepare_files(&[src.to_str().unwrap().to_string()]).unwrap();
    let tid = uuid::Uuid::new_v4().to_string();

    let spec = make_spec(&b, files.clone());
    let task = tokio::spawn(run_outgoing(a.state.clone(), spec, tid.clone()));

    // Wait until roughly a third has been received, then "pull the cable".
    wait_progressing(&a, &tid, 4_000_000);
    {
        // Make sure we are still mid-file (not finished).
        let t = a.log.latest_transfer(&tid).unwrap();
        assert!(t.total_transferred < 11_000_000, "transfer finished too fast");
    }
    // Abort the sender task entirely (connection drops abruptly).
    task.abort();
    // The receiver marks the transfer interrupted and keeps partial state.
    wait_status(&b.log, &tid, "interrupted");
    let part = b.download_dir().join("resume.bin.localdrop-part");
    let part_len = std::fs::metadata(&part).expect("partial file kept").len();
    assert!(part_len > 1_000_000, "unexpected partial size {}", part_len);
    // Metadata must exist for resume.
    assert!(b.state.incoming_metas.lock().unwrap().contains_key(&tid));

    // Relaunch the same transfer with resume forced (simulates the sender's
    // reconnect after a network blip).
    a.state.config.write().unwrap().speed_limit_mbps = 0;
    let mut spec2 = make_spec(&b, files);
    spec2.force_resume = true;
    let task2 = tokio::spawn(run_outgoing(a.state.clone(), spec2, tid.clone()));

    // The receiver must auto-accept the resume without prompting.
    wait_status(&a.log, &tid, "completed");
    wait_status(&b.log, &tid, "completed");
    task2.await.unwrap();

    // Final file must be identical (SHA-256 verified across resume boundary).
    assert_same_file(&src, &b.download_dir().join("resume.bin"));
    assert!(!part.exists(), "partial file was not renamed");
}

/// Receiver rejects an incoming request; sender reports "rejected".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn receiver_rejects() {
    let a = start_node("Node A");
    let b = start_node("Node B");
    a.state.trust_peer(&b.state.identity.fingerprint, "Node B", "windows");
    b.state.trust_peer(&a.state.identity.fingerprint, "Node A", "windows");

    let src = a._dir.path().join("nope.txt");
    write_random_file(&src, 1_000);

    let files = prepare_files(&[src.to_str().unwrap().to_string()]).unwrap();
    let spec = make_spec(&b, files);
    let tid = uuid::Uuid::new_v4().to_string();
    let task = tokio::spawn(run_outgoing(a.state.clone(), spec, tid.clone()));

    let req = b
        .log
        .wait(|e| matches!(e, AppEvent::IncomingRequest { .. }), "B incoming request");
    let req = match req {
        AppEvent::IncomingRequest { request: r } => r,
        _ => unreachable!(),
    };
    assert!(b.state.respond_incoming(&req.transfer_id, false, None));
    wait_status(&a.log, &tid, "rejected");
    task.await.unwrap();
    assert!(!b.download_dir().join("nope.txt").exists());
}

/// Duplicate filenames get deduplicated on the receiver.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn duplicate_filenames() {
    let a = start_node("Node A");
    let b = start_node("Node B");
    a.state.trust_peer(&b.state.identity.fingerprint, "Node B", "windows");
    b.state.trust_peer(&a.state.identity.fingerprint, "Node A", "windows");
    b.state.config.write().unwrap().auto_accept_trusted = true;

    let src = a._dir.path().join("dup.txt");
    write_random_file(&src, 1_000);

    // Send the same file twice in separate transfers.
    for expected in ["dup.txt", "dup (1).txt"] {
        let files = prepare_files(&[src.to_str().unwrap().to_string()]).unwrap();
        let spec = make_spec(&b, files);
        let tid = uuid::Uuid::new_v4().to_string();
        let task = tokio::spawn(run_outgoing(a.state.clone(), spec, tid.clone()));
        wait_status(&a.log, &tid, "completed");
        task.await.unwrap();
        assert!(b.download_dir().join(expected).exists(), "missing {}", expected);
    }
    // A third, pre-existing collision inside one transfer set.
    std::fs::write(b.download_dir().join("dup (2).txt"), b"x").unwrap();
    let files = prepare_files(&[src.to_str().unwrap().to_string()]).unwrap();
    let spec = make_spec(&b, files);
    let tid = uuid::Uuid::new_v4().to_string();
    let task = tokio::spawn(run_outgoing(a.state.clone(), spec, tid.clone()));
    wait_status(&a.log, &tid, "completed");
    task.await.unwrap();
    assert!(b.download_dir().join("dup (3).txt").exists());
}

/// Path traversal attempts are rejected by the receiver sanitizer.
#[tokio::test]
async fn path_traversal_is_blocked() {
    assert!(localdrop_lib::util::sanitize_rel_path("../../evil.txt").is_err());
    assert!(localdrop_lib::util::sanitize_rel_path("a/../../evil.txt").is_err());
    assert!(localdrop_lib::util::sanitize_rel_path("C:/absolute.txt").is_err());
    assert!(localdrop_lib::util::sanitize_rel_path("/absolute.txt").is_err());
    assert!(localdrop_lib::util::sanitize_rel_path("..\\..\\evil.txt").is_err());
    assert!(localdrop_lib::util::sanitize_rel_path("ok/file.txt").is_ok());
    // Traversal characters inside a name are sanitized, not rejected.
    let p = localdrop_lib::util::sanitize_rel_path("what<is>this.txt").unwrap();
    assert!(!p.to_string_lossy().contains('<'));
}
