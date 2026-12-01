//! Outgoing transfers: connection, pairing (initiator role), request,
//! streamed sending with pause/resume/cancel, automatic reconnection and
//! resume from the receiver's byte offsets.

use crate::events::AppEvent;
use crate::handshake::PeerInfo;
use crate::protocol::{
    read_frame, write_data, write_message, FileMeta, Frame, Message, ResumeFile, CHUNK_SIZE,
};
use crate::state::AppState;
use crate::transfer::{emit_transfer, Control, Direction, SpeedTracker, TransferHandle};
use ring::digest::{Context, SHA256};
use std::collections::{HashMap, HashSet};
use std::io::SeekFrom;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::mpsc;

const RETRY_WINDOW: Duration = Duration::from_secs(600);
const MAX_BACKOFF: Duration = Duration::from_secs(15);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(180);
const PAIRING_TIMEOUT: Duration = Duration::from_secs(180);

/// A file prepared for sending.
#[derive(Clone, Debug)]
pub struct PreparedFile {
    pub id: u32,
    pub rel: String,
    pub abs: PathBuf,
    pub size: u64,
}

/// Collects files/folders for sending. Folders are walked recursively and
/// their structure preserved via relative paths.
pub fn prepare_files(paths: &[String]) -> Result<Vec<PreparedFile>, String> {
    let mut out = Vec::new();
    for p in paths {
        let path = PathBuf::from(p);
        let meta = std::fs::metadata(&path)
            .map_err(|e| format!("cannot access \"{}\": {}", p, e))?;
        if meta.is_dir() {
            walk_dir(&path, &path, &mut out, 0)?;
        } else if meta.is_file() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| "invalid file name".to_string())?;
            out.push(PreparedFile {
                id: 0,
                rel: name.to_string(),
                abs: path.clone(),
                size: meta.len(),
            });
        } else {
            return Err(format!("unsupported path type: {}", p));
        }
    }
    if out.is_empty() {
        return Err("nothing to send".into());
    }
    if out.len() > 50_000 {
        return Err("too many files (limit 50000)".into());
    }
    for (i, f) in out.iter_mut().enumerate() {
        f.id = i as u32;
    }
    Ok(out)
}

fn walk_dir(root: &Path, dir: &Path, out: &mut Vec<PreparedFile>, depth: usize) -> Result<(), String> {
    if depth > 64 {
        return Err("folder nesting too deep".into());
    }
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot read folder \"{}\": {}", dir.display(), e))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        // Skip symlinks and junctions to avoid loops.
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            walk_dir(root, &path, out, depth + 1)?;
        } else if ft.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            let meta = entry.metadata().map_err(|e| e.to_string())?;
            out.push(PreparedFile {
                id: 0,
                rel,
                abs: path.clone(),
                size: meta.len(),
            });
        }
    }
    Ok(())
}

pub struct OutgoingSpec {
    /// Peer fingerprint, if known ("" for direct/manual connections).
    pub peer_id: String,
    pub peer_name: String,
    pub addr: SocketAddr,
    pub files: Vec<PreparedFile>,
    pub note: Option<String>,
    /// Start in resume mode (used when re-launching an interrupted transfer).
    pub force_resume: bool,
}

enum Outcome {
    Completed,
    Cancelled,
    Rejected,
}

/// Runs an outgoing transfer to completion, retrying on connection loss.
pub async fn run_outgoing(state: Arc<AppState>, spec: OutgoingSpec, transfer_id: String) {
    let file_tuples: Vec<(u32, String, u64)> = spec
        .files
        .iter()
        .map(|f| (f.id, f.rel.clone(), f.size))
        .collect();
    let handle = state.transfers.create(
        transfer_id.clone(),
        Direction::Out,
        spec.peer_id.clone(),
        spec.peer_name.clone(),
        file_tuples,
        spec.note.clone(),
        None,
    );
    let (control_tx, mut control_rx) = mpsc::unbounded_channel();
    *handle.control.lock().unwrap() = Some(control_tx);
    emit_transfer(state.emitter.as_ref(), &handle);

    let deadline = tokio::time::Instant::now() + RETRY_WINDOW;
    let mut backoff = Duration::from_secs(1);
    let mut attempt: u32 = 0;

    let result = loop {
        attempt += 1;
        handle.set_status(if attempt == 1 {
            "connecting"
        } else {
            "reconnecting"
        });
        emit_transfer(state.emitter.as_ref(), &handle);
        match attempt_transfer(&state, &handle, &spec, &transfer_id, &mut control_rx, attempt > 1 || spec.force_resume).await {
            Ok(Outcome::Completed) => break Ok("completed"),
            Ok(Outcome::Cancelled) => break Ok("cancelled"),
            Ok(Outcome::Rejected) => break Ok("rejected"),
            Err(e) => {
                // Was the user cancelling concurrently?
                if handle.snapshot().status == "cancelling" {
                    break Ok("cancelled");
                }
                if tokio::time::Instant::now() >= deadline {
                    break Err(e);
                }
                log::warn!("transfer attempt failed ({}), retrying", e);
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
        }
    };
    let mut history = state.history.lock().unwrap();
    match result {
        Ok("completed") => {
            handle.set_status("completed");
            history.add(crate::history::entry_for(&handle, "completed", None));
        }
        Ok("cancelled") => {
            handle.set_status("cancelled");
            history.add(crate::history::entry_for(
                &handle,
                "cancelled",
                Some("cancelled".into()),
            ));
        }
        Ok("rejected") => {
            handle.set_status("rejected");
            history.add(crate::history::entry_for(
                &handle,
                "rejected",
                Some("rejected by receiver".into()),
            ));
        }
        _ => {
            let err = result.unwrap_err();
            handle.set_status("failed");
            {
                let mut v = handle.view.write().unwrap();
                v.error = Some(err.clone());
            }
            history.add(crate::history::entry_for(&handle, "failed", Some(err.clone())));
            state.emitter.emit(AppEvent::Toast {
                level: "error".into(),
                message: format!("Transfer to {} failed: {}", spec.peer_name, err),
            });
        }
    }
    emit_transfer(state.emitter.as_ref(), &handle);
}

#[allow(clippy::too_many_lines)]
async fn attempt_transfer(
    state: &Arc<AppState>,
    handle: &Arc<TransferHandle>,
    spec: &OutgoingSpec,
    transfer_id: &str,
    control_rx: &mut mpsc::UnboundedReceiver<Control>,
    is_retry: bool,
) -> Result<Outcome, String> {
    // 1. Connect + handshake
    let conn = crate::handshake::connect(state, spec.addr).await?;
    let peer = conn.peer;
    let shutdown_sock = conn.shutdown_sock;
    if !spec.peer_id.is_empty() && peer.fingerprint != spec.peer_id {
        return Err("device identity changed since it was discovered".into());
    }
    {
        let mut v = handle.view.write().unwrap();
        v.peer_id = peer.fingerprint.clone();
        v.peer_name = peer.name.clone();
    }
    // Refresh the device registry with live info.
    let peer_addr = SocketAddr::new(spec.addr.ip(), peer.port);
    state
        .registry
        .upsert(&peer.fingerprint, &peer.name, &peer.platform, &peer.version, peer_addr, false);
    state.registry.emit_devices(state);

    let (read_half, mut write_half) = tokio::io::split(conn.tls);

    // Reader task: parses frames, forwards messages. When the session goes
    // away (task aborted or returned), the duplicated socket is shut down so
    // the receiver immediately notices the closed connection.
    let (msg_tx, mut msg_rx) = mpsc::channel::<Message>(64);
    tokio::spawn(async move {
        let mut r = read_half;
        let mut sock = shutdown_sock;
        loop {
            tokio::select! {
                res = read_frame(&mut r) => {
                    match res {
                        Ok(Frame::Json(m)) => {
                            if msg_tx.send(m).await.is_err() {
                                break;
                            }
                        }
                        Ok(Frame::Data(_)) => { /* unexpected; ignore */ }
                        Err(e) => {
                            log::debug!("read side closed: {}", e);
                            break;
                        }
                    }
                }
                _ = msg_tx.closed() => {
                    // Session dropped: force-close the TCP connection.
                    use tokio::io::AsyncWriteExt as _;
                    let _ = sock.shutdown().await;
                    break;
                }
            }
        }
    });

    // 2. Pairing (initiator role) if we do not trust the peer yet.
    let mut paired_this_session = false;
    if state.trusted(&peer.fingerprint).is_none() {
        handle.set_status("pairing");
        emit_transfer(state.emitter.as_ref(), handle);
        run_pairing_initiator(state, handle, &mut write_half, &mut msg_rx, &peer).await?;
        paired_this_session = true;
    }

    // 3. Transfer request
    let metas: Vec<FileMeta> = spec
        .files
        .iter()
        .map(|f| FileMeta {
            id: f.id,
            path: f.rel.clone(),
            size: f.size,
            modified: None,
        })
        .collect();
    let total_size: u64 = spec.files.iter().map(|f| f.size).sum();
    write_message(
        &mut write_half,
        &Message::TransferRequest {
            transfer_id: transfer_id.to_string(),
            resume: is_retry,
            files: metas,
            total_size,
            note: spec.note.clone(),
        },
    )
    .await
    .map_err(|e| e.to_string())?;

    handle.set_status("waitingAccept");
    emit_transfer(state.emitter.as_ref(), handle);

    // 4. Wait for the response
    let response = loop {
        tokio::select! {
            cmd = control_rx.recv() => {
                match cmd {
                    Some(Control::Cancel) | None => {
                        let _ = write_message(&mut write_half, &Message::Cancel {
                            transfer_id: transfer_id.to_string(),
                            reason: Some("cancelled by sender".into()),
                        }).await;
                        return Ok(Outcome::Cancelled);
                    }
                    Some(_) => {}
                }
            }
            msg = msg_rx.recv() => {
                match msg {
                    Some(Message::TransferResponse { transfer_id: tid, accepted, reason, resume, .. }) => {
                        if tid != transfer_id {
                            return Err("transfer id mismatch in response".into());
                        }
                        if !accepted {
                            let reason = reason.unwrap_or_default();
                            if reason == "pairing-required" && !paired_this_session {
                                // Peer does not trust us: run pairing, then retry the request.
                                handle.set_status("pairing");
                                emit_transfer(state.emitter.as_ref(), handle);
                                run_pairing_initiator(state, handle, &mut write_half, &mut msg_rx, &peer).await?;
                                paired_this_session = true;
                                write_message(&mut write_half, &Message::TransferRequest {
                                    transfer_id: transfer_id.to_string(),
                                    resume: is_retry,
                                    files: spec.files.iter().map(|f| FileMeta {
                                        id: f.id,
                                        path: f.rel.clone(),
                                        size: f.size,
                                        modified: None,
                                    }).collect(),
                                    total_size,
                                    note: spec.note.clone(),
                                }).await.map_err(|e| e.to_string())?;
                                handle.set_status("waitingAccept");
                                emit_transfer(state.emitter.as_ref(), handle);
                                continue;
                            }
                            if reason == "rejected" {
                                return Ok(Outcome::Rejected);
                            }
                            return Err(format!("request rejected: {}", reason));
                        }
                        break resume.unwrap_or_default();
                    }
                    Some(_) => {}
                    None => return Err("connection closed while waiting for response".into()),
                }
            }
            _ = tokio::time::sleep(RESPONSE_TIMEOUT) => {
                return Err("no response from receiver (timeout)".into());
            }
        }
    };

    // 5. Stream files
    stream_files(
        state,
        handle,
        spec,
        transfer_id,
        &mut write_half,
        &mut msg_rx,
        control_rx,
        response,
    )
    .await
}

// ---------------------------------------------------------------------------
// File streaming
// ---------------------------------------------------------------------------

enum FileChunk {
    Start {
        file_id: u32,
        path: String,
        size: u64,
        offset: u64,
    },
    Data(Vec<u8>),
    End {
        file_id: u32,
        sha256: String,
    },
    Failed {
        error: String,
    },
}

/// Sequentially streams files (from `start_idx`) through the channel,
/// hashing as it goes. When `offsets` contains an entry the file is resumed
/// from that offset (its prefix is read through the hasher but not sent).
fn spawn_file_reader(
    files: Vec<PreparedFile>,
    start_idx: usize,
    mut offsets: HashMap<u32, u64>,
    skip: HashSet<u32>,
) -> mpsc::Receiver<FileChunk> {
    let (tx, rx) = mpsc::channel::<FileChunk>(8);
    tokio::spawn(async move {
        for f in files.into_iter().skip(start_idx) {
            if skip.contains(&f.id) {
                continue;
            }
            let offset = offsets.remove(&f.id).unwrap_or(0);
            let mut file = match tokio::fs::File::open(&f.abs).await {
                Ok(file) => file,
                Err(e) => {
                    let _ = tx
                        .send(FileChunk::Failed {
                            error: format!("cannot open \"{}\": {}", f.rel, e),
                        })
                        .await;
                    continue;
                }
            };
            let mut hasher = Context::new(&SHA256);
            let mut resume_offset = 0u64;
            if offset > 0 {
                // Feed the prefix through the hash without sending it.
                let mut remaining = offset;
                let mut buf = vec![0u8; CHUNK_SIZE];
                let mut ok = true;
                while remaining > 0 {
                    let want = remaining.min(buf.len() as u64) as usize;
                    match file.read(&mut buf[..want]).await {
                        Ok(0) => {
                            ok = false;
                            break;
                        }
                        Ok(n) => {
                            hasher.update(&buf[..n]);
                            remaining -= n as u64;
                        }
                        Err(e) => {
                            ok = false;
                            let _ = tx
                                .send(FileChunk::Failed {
                                    error: format!("read error: {}", e),
                                })
                                .await;
                            break;
                        }
                    }
                }
                if !ok {
                    continue;
                }
                resume_offset = offset;
            } else {
                if let Err(e) = file.seek(SeekFrom::Start(0)).await {
                    let _ = tx
                        .send(FileChunk::Failed {
                            error: format!("seek error: {}", e),
                        })
                        .await;
                    continue;
                }
            }
            if tx
                .send(FileChunk::Start {
                    file_id: f.id,
                    path: f.rel.clone(),
                    size: f.size,
                    offset: resume_offset,
                })
                .await
                .is_err()
            {
                return; // writer dropped; stop
            }
            let mut buf = vec![0u8; CHUNK_SIZE];
            loop {
                match file.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        hasher.update(&buf[..n]);
                        if tx.send(FileChunk::Data(buf[..n].to_vec())).await.is_err() {
                            return;
                        }
                    }
                    Err(e) => {
                        let _ = tx
                            .send(FileChunk::Failed {
                                error: format!("read error: {}", e),
                            })
                            .await;
                        break;
                    }
                }
            }
            let sha = crate::util::hex(hasher.finish().as_ref());
            if tx
                .send(FileChunk::End {
                    file_id: f.id,
                    sha256: sha,
                })
                .await
                .is_err()
            {
                return;
            }
        }
    });
    rx
}

#[allow(clippy::too_many_arguments)]
#[allow(unused_assignments)]
async fn stream_files(
    state: &Arc<AppState>,
    handle: &Arc<TransferHandle>,
    spec: &OutgoingSpec,
    transfer_id: &str,
    write_half: &mut tokio::io::WriteHalf<tokio_rustls::TlsStream<tokio::net::TcpStream>>,
    msg_rx: &mut mpsc::Receiver<Message>,
    control_rx: &mut mpsc::UnboundedReceiver<Control>,
    resume: Vec<ResumeFile>,
) -> Result<Outcome, String> {
    // Compute resume offsets / completed files.
    let mut offsets: HashMap<u32, u64> = HashMap::new();
    let mut done: HashSet<u32> = HashSet::new();
    for r in &resume {
        if r.done {
            done.insert(r.file_id);
        } else if r.received > 0 {
            offsets.insert(r.file_id, r.received);
        }
    }
    // Advance start_idx past files fully done, but keep at least the first
    // non-done file. Also drop offsets for files before start_idx.
    let start_idx = spec
        .files
        .iter()
        .take_while(|f| done.contains(&f.id))
        .count();
    // Count bytes already accounted for.
    let mut already = 0u64;
    for f in &spec.files {
        if done.contains(&f.id) {
            already += f.size;
        } else if let Some(off) = offsets.get(&f.id) {
            already += off;
        }
    }
    {
        let mut v = handle.view.write().unwrap();
        v.total_transferred = already;
        for f in v.files.iter_mut() {
            if done.contains(&f.id) {
                f.transferred = f.size;
                f.status = "done".into();
            } else if let Some(off) = offsets.get(&f.id) {
                f.transferred = *off;
            }
        }
    }
    emit_transfer(state.emitter.as_ref(), handle);

    let mut chunk_rx = spawn_file_reader(spec.files.clone(), start_idx, offsets.clone(), done.clone());
    let mut reader_alive = true;
    let mut paused = false;
    // Files whose FileEnd has been handed to the writer (done files count
    // as sent; they are skipped by the reader).
    let mut sent_end: HashSet<u32> = done.clone();
    let mut acked: HashSet<u32> = done.clone();
    let mut retries: HashMap<u32, u32> = HashMap::new();
    let mut tracker = SpeedTracker::default();
    let mut last_emit = tokio::time::Instant::now() - Duration::from_secs(1);
    let total_files = spec.files.len();
    let total_size = spec.files.iter().map(|f| f.size).sum::<u64>();
    let mut transferred = already;
    let limit_mbps = state.config.read().unwrap().speed_limit_mbps;
    let mut all_files_sent = false;
    let mut speed: f64 = 0.0;

    loop {
        let chunk_fut = async {
            if reader_alive && !paused {
                chunk_rx.recv().await
            } else {
                std::future::pending::<Option<FileChunk>>().await
            }
        };
        tokio::select! {
            cmd = control_rx.recv() => {
                match cmd {
                    Some(Control::Pause) => {
                        paused = true;
                        handle.set_status("paused");
                        emit_transfer(state.emitter.as_ref(), handle);
                        let _ = write_message(write_half, &Message::Pause { transfer_id: transfer_id.to_string() }).await;
                    }
                    Some(Control::Resume) => {
                        paused = false;
                        handle.set_status("inProgress");
                        emit_transfer(state.emitter.as_ref(), handle);
                        let _ = write_message(write_half, &Message::Resume { transfer_id: transfer_id.to_string() }).await;
                    }
                    Some(Control::Cancel) | None => {
                        handle.set_status("cancelling");
                        let _ = write_message(write_half, &Message::Cancel {
                            transfer_id: transfer_id.to_string(),
                            reason: Some("cancelled by sender".into()),
                        }).await;
                        return Ok(Outcome::Cancelled);
                    }
                }
            }
            msg = msg_rx.recv() => {
                match msg {
                    Some(Message::FileAck { file_id, ok, error, .. }) => {
                        if ok {
                            acked.insert(file_id);
                            {
                                let mut v = handle.view.write().unwrap();
                                if let Some(f) = v.files.iter_mut().find(|f| f.id == file_id) {
                                    f.status = "done".into();
                                    f.transferred = f.size;
                                }
                            }
                            if acked.len() >= total_files {
                                // All files verified by the receiver.
                                write_message(write_half, &Message::Complete {
                                    transfer_id: transfer_id.to_string(),
                                }).await.map_err(|e| e.to_string())?;
                                return Ok(Outcome::Completed);
                            }
                        } else {
                            // Hash mismatch or open failure on receiver:
                            // retransmit the file from scratch (bounded retries).
                            let count = retries.entry(file_id).or_insert(0);
                            *count += 1;
                            if *count > 2 {
                                return Err(format!(
                                    "receiver rejected file {} repeatedly: {}",
                                    file_id,
                                    error.unwrap_or_default()
                                ));
                            }
                            log::warn!("retransmitting file {} from scratch ({})", file_id, error.unwrap_or_default());
                            let start = spec.files.iter().position(|f| f.id == file_id)
                                .ok_or_else(|| "unknown file in ack".to_string())?;
                            // Reset progress for this file.
                            {
                                let mut v = handle.view.write().unwrap();
                                if let Some(f) = v.files.iter_mut().find(|f| f.id == file_id) {
                                    transferred = transferred.saturating_sub(f.transferred);
                                    f.transferred = 0;
                                    f.status = "pending".into();
                                }
                            }
                            done.remove(&file_id);
                            acked.remove(&file_id);
                            offsets.remove(&file_id);
                            sent_end.remove(&file_id);
                            chunk_rx = spawn_file_reader(spec.files.clone(), start, offsets.clone(), done.clone());
                            reader_alive = true;
                        }
                    }
                    Some(Message::Pause { .. }) => {
                        paused = true;
                        handle.set_status("paused");
                        emit_transfer(state.emitter.as_ref(), handle);
                    }
                    Some(Message::Resume { .. }) => {
                        paused = false;
                        handle.set_status("inProgress");
                        emit_transfer(state.emitter.as_ref(), handle);
                    }
                    Some(Message::Cancel { transfer_id: t, reason }) => {
                        if t == transfer_id {
                            let mut v = handle.view.write().unwrap();
                            v.error = Some(reason.unwrap_or_else(|| "cancelled by receiver".into()));
                            return Ok(Outcome::Cancelled);
                        }
                    }
                    Some(Message::Error { transfer_id: Some(t), message }) => {
                        if t == transfer_id {
                            return Err(format!("receiver error: {}", message));
                        }
                    }
                    Some(Message::Error { transfer_id: None, message }) => {
                        return Err(format!("receiver error: {}", message));
                    }
                    Some(_) => {}
                    None => {
                        // Reader task died: connection closed.
                        return Err("connection lost".into());
                    }
                }
            }
            chunk = chunk_fut => {
                match chunk {
                    Some(FileChunk::Start { file_id, path, size, offset }) => {
                        write_message(write_half, &Message::FileStart {
                            transfer_id: transfer_id.to_string(),
                            file_id,
                            path,
                            size,
                            offset,
                        }).await.map_err(|e| e.to_string())?;
                        handle.set_status("inProgress");
                        {
                            let mut v = handle.view.write().unwrap();
                            if let Some(f) = v.files.iter_mut().find(|f| f.id == file_id) {
                                f.status = "active".into();
                            }
                        }
                        emit_transfer(state.emitter.as_ref(), handle);
                    }
                    Some(FileChunk::Data(d)) => {
                        state.limiter.lock().await.acquire(d.len(), limit_mbps).await;
                        write_data(write_half, &d).await.map_err(|e| e.to_string())?;
                        transferred += d.len() as u64;
                        {
                            let mut stats = state.stats.lock().unwrap();
                            stats.add_sent(d.len() as u64);
                        }
                        speed = tracker.sample(transferred);
                        if last_emit.elapsed() >= Duration::from_millis(300) {
                            last_emit = tokio::time::Instant::now();
                            let mut v = handle.view.write().unwrap();
                            v.total_transferred = transferred;
                            v.speed = speed;
                            let elapsed = (crate::util::now_ms() - v.started_at) as f64 / 1000.0;
                            if elapsed > 0.5 {
                                v.avg_speed = transferred as f64 / elapsed;
                            }
                            if speed > 1.0 && total_size > transferred {
                                v.eta_secs = (total_size - transferred) as f64 / speed;
                            }
                            if let Some(cur) = current_file_id(&v) {
                                if let Some(f) = v.files.iter_mut().find(|f| f.id == cur) {
                                    f.transferred += d.len() as u64;
                                }
                            }
                            drop(v);
                            emit_transfer(state.emitter.as_ref(), handle);
                        }
                    }
                    Some(FileChunk::End { file_id, sha256 }) => {
                        write_message(write_half, &Message::FileEnd {
                            transfer_id: transfer_id.to_string(),
                            file_id,
                            sha256,
                        }).await.map_err(|e| e.to_string())?;
                        sent_end.insert(file_id);
                        // Progress: mark file fully sent (awaiting ack).
                        let mut v = handle.view.write().unwrap();
                        if let Some(f) = v.files.iter_mut().find(|f| f.id == file_id) {
                            f.transferred = f.size;
                        }
                    }
                    Some(FileChunk::Failed { error }) => {
                        return Err(error);
                    }
                    None => {
                        // Reader finished all files.
                        reader_alive = false;
                        if all_files_sent {
                            return Err("no more data to send but transfer unfinished".into());
                        }
                        // If the reader stopped without sending FileEnd for
                        // every file, waiting for acks would hang forever —
                        // fail fast so the retry loop can take over.
                        if sent_end.len() < total_files {
                            return Err(format!(
                                "file reader ended after {}/{} files",
                                sent_end.len(),
                                total_files
                            ));
                        }
                        all_files_sent = true;
                        // Wait for remaining acks in the msg branch.
                    }
                }
            }
        }
    }
}

fn current_file_id(v: &crate::views::TransferView) -> Option<u32> {
    v.files.iter().find(|f| f.status == "active").map(|f| f.id)
}

// ---------------------------------------------------------------------------
// Pairing (initiator role)
// ---------------------------------------------------------------------------

async fn run_pairing_initiator(
    state: &Arc<AppState>,
    handle: &Arc<TransferHandle>,
    write_half: &mut tokio::io::WriteHalf<tokio_rustls::TlsStream<tokio::net::TcpStream>>,
    msg_rx: &mut mpsc::Receiver<Message>,
    peer: &PeerInfo,
) -> Result<(), String> {
    let keys = crate::pairing::PairingKeys::generate();
    write_message(
        write_half,
        &Message::PairInit {
            eph: keys.public_base64(),
        },
    )
    .await
    .map_err(|e| e.to_string())?;

    // Wait for PairInitAck
    let eph = loop {
        tokio::select! {
            msg = msg_rx.recv() => {
                match msg {
                    Some(Message::PairInitAck { eph }) => break eph,
                    Some(Message::PairReject { reason }) => {
                        return Err(format!("pairing rejected: {}", reason));
                    }
                    Some(Message::PairCancel {}) => return Err("pairing cancelled by peer".into()),
                    Some(_) => {}
                    None => return Err("connection closed during pairing".into()),
                }
            }
            _ = tokio::time::sleep(PAIRING_TIMEOUT) => {
                return Err("pairing timed out".into());
            }
        }
    };

    let secrets = keys.derive(&eph)?;
    let pairing_id = uuid::Uuid::new_v4().to_string();

    // Show the PIN on this device.
    state
        .emitter
        .emit(AppEvent::Pairing {
            pairing: crate::views::PairingEventView {
                pairing_id: pairing_id.clone(),
                phase: "show-pin".into(),
                device_id: peer.fingerprint.clone(),
                device_name: peer.name.clone(),
                pin: Some(secrets.pin.clone()),
                code: Some(secrets.code.clone()),
                error: None,
            },
        });

    // Allow the local user to cancel pairing via the UI.
    let (cancel_tx, mut cancel_rx) = mpsc::unbounded_channel::<()>();
    state.register_pairing_cancel(&pairing_id, cancel_tx);

    let result = loop {
        tokio::select! {
            _ = cancel_rx.recv() => {
                break Err("pairing cancelled".into());
            }
            msg = msg_rx.recv() => {
                match msg {
                    Some(Message::PairAccept {}) => {
                        break Ok(());
                    }
                    Some(Message::PairReject { reason }) => {
                        break Err(format!("pairing rejected: {}", reason));
                    }
                    Some(Message::PairCancel {}) => {
                        break Err("pairing cancelled by peer".into());
                    }
                    Some(Message::Ping {}) => {
                        let _ = write_message(write_half, &Message::Pong {}).await;
                    }
                    Some(_) => {}
                    None => return Err("connection closed during pairing".into()),
                }
            }
            _ = tokio::time::sleep(PAIRING_TIMEOUT) => {
                break Err("pairing timed out".into());
            }
        }
    };

    state.unregister_pairing(&pairing_id);

    match result {
        Ok(()) => {
            // Trust the peer (TOFU: bound to the certificate we verified
            // through the PIN-derived shared secret).
            state.trust_peer(&peer.fingerprint, &peer.name, &peer.platform);
            state
                .emitter
                .emit(AppEvent::Pairing {
                    pairing: crate::views::PairingEventView {
                        pairing_id: pairing_id.clone(),
                        phase: "success".into(),
                        device_id: peer.fingerprint.clone(),
                        device_name: peer.name.clone(),
                        pin: None,
                        code: None,
                        error: None,
                    },
                });
            let _ = handle;
            Ok(())
        }
        Err(e) => {
            let _ = write_message(write_half, &Message::PairCancel {}).await;
            state
                .emitter
                .emit(AppEvent::Pairing {
                    pairing: crate::views::PairingEventView {
                        pairing_id: pairing_id.clone(),
                        phase: if e.contains("cancelled") {
                            "cancelled".into()
                        } else {
                            "failed".into()
                        },
                        device_id: peer.fingerprint.clone(),
                        device_name: peer.name.clone(),
                        pin: None,
                        code: None,
                        error: Some(e.clone()),
                    },
                });
            Err(format!("pairing failed: {}", e))
        }
    }
}

/// Standalone pairing flow (Devices page "Pair" action).
pub async fn run_pairing_only(state: Arc<AppState>, addr: SocketAddr, expected_peer: &str) {
    let result: Result<(), String> = async {
        let conn = crate::handshake::connect(&state, addr).await?;
        let peer = conn.peer;
        if !expected_peer.is_empty() && peer.fingerprint != expected_peer {
            return Err("device identity changed".into());
        }
        if state.trusted(&peer.fingerprint).is_some() {
            state.emitter.emit(AppEvent::Toast {
                level: "info".into(),
                message: format!("{} is already paired with this computer.", peer.name),
            });
            return Ok(());
        }
        let (read_half, mut write_half) = tokio::io::split(conn.tls);
        let mut shutdown_sock = conn.shutdown_sock;
        let (msg_tx, mut msg_rx) = mpsc::channel::<Message>(16);
        tokio::spawn(async move {
            let mut r = read_half;
            while let Ok(Frame::Json(m)) = read_frame(&mut r).await {
                if msg_tx.send(m).await.is_err() {
                    break;
                }
            }
            use tokio::io::AsyncWriteExt as _;
            let _ = shutdown_sock.shutdown().await;
        });
        run_pairing_initiator(&state, &dummy_handle(&state, &peer), &mut write_half, &mut msg_rx, &peer).await?;
        Ok(())
    }
    .await;
    if let Err(e) = result {
        state.emitter.emit(AppEvent::Toast {
            level: "error".into(),
            message: format!("Pairing failed: {}", e),
        });
    }
}

fn dummy_handle(state: &Arc<AppState>, peer: &PeerInfo) -> Arc<TransferHandle> {
    // A lightweight handle so the pairing UI has a transfer-ish context.
    let handle = state.transfers.create(
        format!("pairing-{}", uuid::Uuid::new_v4()),
        Direction::Out,
        peer.fingerprint.clone(),
        peer.name.clone(),
        vec![],
        None,
        None,
    );
    handle.set_status("pairing");
    handle
}
