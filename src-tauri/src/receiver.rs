//! Incoming connections: pairing (responder role), transfer requests and
//! streamed file reception with SHA-256 verification, pause/resume/cancel
//! and resume-after-disconnect support.

use crate::events::AppEvent;
use crate::handshake::PeerInfo;
use crate::protocol::{read_frame, write_message, FileMeta, Frame, Message, ResumeFile};
use crate::state::AppState;
use crate::transfer::{emit_transfer, Control, Direction, TransferHandle};
use crate::util::{is_within, now_ms, sanitize_rel_path, unique_path};
use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::mpsc;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const PAIRING_TIMEOUT: Duration = Duration::from_secs(120);

// ---------------------------------------------------------------------------
// Persisted metadata for interrupted incoming transfers
// ---------------------------------------------------------------------------

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct MetaFile {
    file_id: u32,
    rel: String,
    final_path: String,
    part_path: String,
    size: u64,
    received: u64,
    done: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct Meta {
    transfer_id: String,
    peer_id: String,
    peer_name: String,
    dest_root: String,
    note: Option<String>,
    files: Vec<MetaFile>,
    updated_at: u64,
}

impl Meta {
    fn path_for(state: &AppState, transfer_id: &str) -> PathBuf {
        state
            .config_dir
            .join("incoming")
            .join(format!("{}.json", transfer_id))
    }

    fn save(&self, state: &AppState) {
        let path = Meta::path_for(state, &self.transfer_id);
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(&path, json);
        }
        state
            .incoming_metas
            .lock()
            .unwrap()
            .insert(self.transfer_id.clone(), path);
    }

    fn load(state: &AppState, transfer_id: &str) -> Option<Meta> {
        let path = Meta::path_for(state, transfer_id);
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn remove(state: &AppState, transfer_id: &str) {
        let path = Meta::path_for(state, transfer_id);
        let _ = std::fs::remove_file(&path);
        state.incoming_metas.lock().unwrap().remove(transfer_id);
    }
}

/// Sweeps stale incoming metadata at startup: entries updated within the
/// last hour stay resumable; older ones become failed history entries
/// (partial files are kept on disk for manual recovery).
pub fn sweep_stale_metas(state: &Arc<AppState>) {
    let dir = state.config_dir.join("incoming");
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let cutoff = now_ms().saturating_sub(60 * 60 * 1000);
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Ok(meta) = serde_json::from_str::<Meta>(&text) else { continue };
        if meta.updated_at < cutoff {
            let _ = std::fs::remove_file(&path);
            let handle = state.transfers.create(
                meta.transfer_id.clone(),
                Direction::In,
                meta.peer_id.clone(),
                meta.peer_name.clone(),
                meta.files
                    .iter()
                    .map(|f| (f.file_id, f.rel.clone(), f.size))
                    .collect(),
                meta.note.clone(),
                Some(meta.dest_root.clone()),
            );
            {
                let mut v = handle.view.write().unwrap();
                v.total_transferred = meta.files.iter().map(|f| f.received).sum();
                v.status = "failed".into();
                v.error = Some("interrupted".into());
                v.finished_at = Some(now_ms());
            }
            let mut history = state.history.lock().unwrap();
            history.add(crate::history::entry_for(
                &handle,
                "failed",
                Some("interrupted".to_string()),
            ));
        } else {
            state
                .incoming_metas
                .lock()
                .unwrap()
                .insert(meta.transfer_id.clone(), path);
        }
    }
}

// ---------------------------------------------------------------------------
// Incoming session
// ---------------------------------------------------------------------------

struct IncomingFile {
    id: u32,
    rel: String,
    final_path: PathBuf,
    part_path: PathBuf,
    size: u64,
    received: u64,
    done: bool,
    file: Option<tokio::fs::File>,
    hasher: Option<Context>,
}

struct IncomingSession {
    transfer_id: String,
    peer_name: String,
    dest_root: PathBuf,
    files: HashMap<u32, IncomingFile>,
    handle: Arc<TransferHandle>,
    meta: Meta,
    last_emit: std::time::Instant,
    last_meta_save: std::time::Instant,
}

impl IncomingSession {
    fn total_progress(&self) -> u64 {
        self.files.values().map(|f| f.received).sum()
    }

    fn all_done(&self) -> bool {
        self.files.values().all(|f| f.done)
    }

    fn sync_meta(&mut self, state: &AppState) {
        self.meta.files = self
            .files
            .values()
            .map(|f| MetaFile {
                file_id: f.id,
                rel: f.rel.clone(),
                final_path: f.final_path.to_string_lossy().to_string(),
                part_path: f.part_path.to_string_lossy().to_string(),
                size: f.size,
                received: f.received,
                done: f.done,
            })
            .collect();
        self.meta.updated_at = now_ms();
        self.meta.save(state);
    }

    /// The file currently being streamed (opened, not yet verified).
    fn current_id(&self) -> Option<u32> {
        self.files
            .values()
            .find(|f| f.file.is_some() && !f.done)
            .map(|f| f.id)
    }

    /// Updates progress views (rate limited).
    fn emit(&mut self, state: &AppState) {
        if self.last_emit.elapsed() < Duration::from_millis(300) {
            return;
        }
        self.last_emit = std::time::Instant::now();
        let mut v = self.handle.view.write().unwrap();
        v.total_transferred = self.total_progress();
        for f in self.files.values() {
            if let Some(fv) = v.files.iter_mut().find(|fv| fv.id == f.id) {
                fv.transferred = f.received;
                fv.status = if f.done {
                    "done".into()
                } else if f.file.is_some() {
                    "active".into()
                } else {
                    "pending".into()
                };
            }
        }
        drop(v);
        emit_transfer(state.emitter.as_ref(), &self.handle);
    }
}

// ---------------------------------------------------------------------------
// Connection handling
// ---------------------------------------------------------------------------

enum Flow {
    Continue,
    Break,
}

pub async fn handle_connection(
    state: Arc<AppState>,
    stream: tokio_rustls::TlsStream<tokio::net::TcpStream>,
    peer: PeerInfo,
) {
    let (r, write_half) = tokio::io::split(stream);

    // Writer task: serializes all outgoing messages.
    let (out_tx, mut out_rx) = mpsc::channel::<Message>(64);
    tokio::spawn(async move {
        let mut w = write_half;
        while let Some(msg) = out_rx.recv().await {
            if write_message(&mut w, &msg).await.is_err() {
                break;
            }
        }
    });

    // Frame reader task. `read_frame` is NOT cancellation-safe (a cancelled
    // `read_exact` loses buffered bytes), so frames are read sequentially by
    // this dedicated task and forwarded through a channel; `recv()` is
    // cancellation-safe and can be used inside `select!`.
    let (frame_tx, mut frame_rx) = mpsc::channel::<Frame>(32);
    tokio::spawn(async move {
        let mut r = r;
        while let Ok(frame) = read_frame(&mut r).await {
            if frame_tx.send(frame).await.is_err() {
                break;
            }
        }
        // Reader exited (connection closed); dropping frame_tx unblocks the
        // main loop's `frame_rx.recv()` with None.
    });

    // Control commands flow through a forwarding task (created together with
    // each session) into this channel, which this loop owns exclusively.
    let (ctrl_fwd_tx, ctrl_fwd_rx) = mpsc::unbounded_channel::<Control>();
    let mut ctrl_rx_opt: Option<mpsc::UnboundedReceiver<Control>> = Some(ctrl_fwd_rx);

    let mut session: Option<IncomingSession> = None;

    loop {
        // Pending future when the control channel is closed, to avoid a
        // busy loop on `recv() == None`.
        let ctrl_fut = async {
            match ctrl_rx_opt.as_mut() {
                Some(rx) => rx.recv().await,
                None => std::future::pending::<Option<Control>>().await,
            }
        };
        tokio::select! {
            cmd = ctrl_fut => {
                match cmd {
                    Some(Control::Pause) => {
                        if let Some(s) = session.as_ref() {
                            let _ = out_tx.send(Message::Pause { transfer_id: s.transfer_id.clone() }).await;
                            s.handle.set_status("paused");
                            emit_transfer(state.emitter.as_ref(), &s.handle);
                        }
                    }
                    Some(Control::Resume) => {
                        if let Some(s) = session.as_ref() {
                            let _ = out_tx.send(Message::Resume { transfer_id: s.transfer_id.clone() }).await;
                            s.handle.set_status("inProgress");
                            emit_transfer(state.emitter.as_ref(), &s.handle);
                        }
                    }
                    Some(Control::Cancel) => {
                        if let Some(s) = session.as_mut() {
                            let _ = out_tx.send(Message::Cancel {
                                transfer_id: s.transfer_id.clone(),
                                reason: Some("cancelled by receiver".into()),
                            }).await;
                            cancel_incoming(&state, s, "cancelled by receiver".to_string()).await;
                        }
                        break;
                    }
                    None => {
                        // Forwarder exited; disable this branch.
                        ctrl_rx_opt = None;
                    }
                }
            }
            frame = frame_rx.recv() => {
                let Some(frame) = frame else {
                    log::info!("connection from {} closed", peer.name);
                    break;
                };
                match frame {
                    Frame::Data(d) => {
                        if !handle_data(&state, &mut session, &d).await {
                            break;
                        }
                    }
                    Frame::Json(msg) => {
                        match handle_message(&state, &mut session, &mut frame_rx, &out_tx, msg, &peer, ctrl_fwd_tx.clone()).await {
                            Flow::Continue => {}
                            Flow::Break => break,
                        }
                    }
                }
            }
        }
    }

    // Disconnect: preserve interrupted sessions so senders can resume.
    if let Some(s) = session.as_mut() {
        let status = s.handle.snapshot().status;
        if !crate::transfer::is_terminal(&status) {
            s.handle.set_status("interrupted");
            s.sync_meta(&state);
            emit_transfer(state.emitter.as_ref(), &s.handle);
            log::info!(
                "incoming transfer {} interrupted; partial state kept for resume",
                s.transfer_id
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_message(
    state: &Arc<AppState>,
    session: &mut Option<IncomingSession>,
    frame_rx: &mut mpsc::Receiver<Frame>,
    out_tx: &mpsc::Sender<Message>,
    msg: Message,
    peer: &PeerInfo,
    ctrl_fwd: mpsc::UnboundedSender<Control>,
) -> Flow {
    match msg {
        Message::Ping {} => {
            let _ = out_tx.try_send(Message::Pong {});
            Flow::Continue
        }
        Message::Pong {} => Flow::Continue,
        Message::Hello { .. } => Flow::Continue,

        Message::PairInit { eph } => {
            handle_pairing_responder(state, frame_rx, out_tx, peer, eph).await
        }

        Message::TransferRequest {
            transfer_id,
            resume,
            files,
            total_size,
            note,
        } => {
            handle_transfer_request(
                state, session, frame_rx, out_tx, peer, transfer_id, resume, files, total_size, note, ctrl_fwd,
            )
            .await
        }

        Message::FileStart {
            transfer_id,
            file_id,
            path,
            size,
            offset,
        } => {
            let Some(s) = session.as_mut() else {
                let _ = out_tx.try_send(Message::Error {
                    transfer_id: Some(transfer_id),
                    message: "no active session".into(),
                });
                return Flow::Break;
            };
            if s.transfer_id != transfer_id {
                let _ = out_tx.try_send(Message::Error {
                    transfer_id: Some(transfer_id),
                    message: "unknown transfer".into(),
                });
                return Flow::Break;
            }
            match open_incoming_file(s, file_id, &path, size, offset).await {
                Ok(()) => {
                    s.handle.set_status("inProgress");
                    s.emit(state);
                    Flow::Continue
                }
                Err(e) => {
                    log::warn!("cannot open incoming file {}: {}", file_id, e);
                    let _ = out_tx.try_send(Message::FileAck {
                        transfer_id: s.transfer_id.clone(),
                        file_id,
                        ok: false,
                        error: Some(e),
                    });
                    Flow::Continue
                }
            }
        }

        Message::FileEnd {
            transfer_id,
            file_id,
            sha256,
        } => {
            let Some(s) = session.as_mut() else {
                return Flow::Break;
            };
            if s.transfer_id != transfer_id {
                return Flow::Break;
            }
            match finish_incoming_file(s, file_id, &sha256).await {
                Ok(()) => {
                    let _ = out_tx.try_send(Message::FileAck {
                        transfer_id: s.transfer_id.clone(),
                        file_id,
                        ok: true,
                        error: None,
                    });
                    s.sync_meta(state);
                    s.emit(state);
                    Flow::Continue
                }
                Err(e) => {
                    log::warn!("file {} failed verification: {}", file_id, e);
                    let _ = out_tx.try_send(Message::FileAck {
                        transfer_id: s.transfer_id.clone(),
                        file_id,
                        ok: false,
                        error: Some(e),
                    });
                    Flow::Continue
                }
            }
        }

        Message::Pause { transfer_id } => {
            if let Some(s) = session.as_ref() {
                if s.transfer_id == transfer_id {
                    s.handle.set_status("paused");
                    emit_transfer(state.emitter.as_ref(), &s.handle);
                }
            }
            Flow::Continue
        }

        Message::Resume { transfer_id } => {
            if let Some(s) = session.as_ref() {
                if s.transfer_id == transfer_id {
                    s.handle.set_status("inProgress");
                    emit_transfer(state.emitter.as_ref(), &s.handle);
                }
            }
            Flow::Continue
        }

        Message::Cancel {
            transfer_id,
            reason,
        } => {
            if let Some(s) = session.as_mut() {
                if s.transfer_id == transfer_id || transfer_id.is_empty() {
                    cancel_incoming(
                        state,
                        s,
                        reason.unwrap_or_else(|| "cancelled by sender".into()),
                    )
                    .await;
                }
            }
            Flow::Break
        }

        Message::Complete { transfer_id } => {
            let Some(s) = session.as_mut() else {
                return Flow::Break;
            };
            if s.transfer_id != transfer_id {
                return Flow::Break;
            }
            if s.all_done() {
                complete_incoming(state, s).await;
                Flow::Continue
            } else {
                let _ = out_tx.try_send(Message::Error {
                    transfer_id: Some(s.transfer_id.clone()),
                    message: "transfer marked complete but files are missing".into(),
                });
                s.handle.set_status("failed");
                {
                    let mut v = s.handle.view.write().unwrap();
                    v.error = Some("incomplete transfer".into());
                }
                emit_transfer(state.emitter.as_ref(), &s.handle);
                Flow::Break
            }
        }

        Message::Error {
            transfer_id,
            message,
        } => {
            if let Some(s) = session.as_ref() {
                let matches = transfer_id
                    .as_ref()
                    .map(|t| *t == s.transfer_id)
                    .unwrap_or(true);
                if matches {
                    s.handle.set_status("failed");
                    {
                        let mut v = s.handle.view.write().unwrap();
                        v.error = Some(message.clone());
                    }
                    emit_transfer(state.emitter.as_ref(), &s.handle);
                    let mut history = state.history.lock().unwrap();
                    history.add(crate::history::entry_for(
                        &s.handle,
                        "failed",
                        Some(message),
                    ));
                    return Flow::Break;
                }
            }
            Flow::Continue
        }

        _ => Flow::Continue,
    }
}

async fn handle_data(
    state: &Arc<AppState>,
    session: &mut Option<IncomingSession>,
    data: &[u8],
) -> bool {
    let Some(s) = session.as_mut() else {
        return false;
    };
    let Some(file_id) = s.current_id() else {
        return false;
    };
    let Some(f) = s.files.get_mut(&file_id) else {
        return false;
    };
    if f.done {
        return true; // stray data after FileEnd; ignore
    }
    let len = data.len() as u64;
    if f.received + len > f.size {
        log::warn!("data overflow on file {}", file_id);
        return false;
    }
    let Some(file) = f.file.as_mut() else {
        return false;
    };
    if let Some(h) = f.hasher.as_mut() {
        h.update(data);
    }
    if let Err(e) = file.seek(std::io::SeekFrom::Start(f.received)).await {
        log::warn!("seek failed: {}", e);
        return false;
    }
    if let Err(e) = file.write_all(data).await {
        log::warn!("write failed: {}", e);
        return false;
    }
    f.received += len;
    {
        let mut stats = state.stats.lock().unwrap();
        stats.add_received(len);
    }
    if s.last_emit.elapsed() >= Duration::from_millis(300) {
        s.emit(state);
    }
    if s.last_meta_save.elapsed() >= Duration::from_secs(5) {
        s.sync_meta(state);
        s.last_meta_save = std::time::Instant::now();
    }
    true
}

async fn open_incoming_file(
    s: &mut IncomingSession,
    file_id: u32,
    path: &str,
    size: u64,
    offset: u64,
) -> Result<(), String> {
    let f = s
        .files
        .get_mut(&file_id)
        .ok_or_else(|| "unknown file id".to_string())?;
    if f.done {
        return Ok(()); // already complete (resume skip)
    }
    let rel = sanitize_rel_path(path)?;
    if rel != PathBuf::from(&f.rel) {
        return Err("path mismatch".into());
    }
    if size != f.size {
        return Err("size mismatch".into());
    }

    let mut file = tokio::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .open(&f.part_path)
        .await
        .map_err(|e| format!("open failed: {}", e))?;
    let mut hasher = Context::new(&SHA256);

    if offset == 0 {
        file.set_len(0)
            .await
            .map_err(|e| format!("truncate failed: {}", e))?;
        f.received = 0;
    } else {
        let cur_len = file.metadata().await.map_err(|e| e.to_string())?.len();
        if cur_len < offset {
            return Err("resume offset mismatch".into());
        }
        file.set_len(offset)
            .await
            .map_err(|e| format!("truncate failed: {}", e))?;
        seed_hasher(&mut file, offset, &mut hasher).await?;
        f.received = offset;
    }
    f.file = Some(file);
    f.hasher = Some(hasher);
    Ok(())
}

/// Reads `[0, offset)` from the partial file through the hasher so the
/// final SHA-256 covers the whole file across resumes.
async fn seed_hasher(
    file: &mut tokio::fs::File,
    offset: u64,
    hasher: &mut Context,
) -> Result<(), String> {
    file.seek(std::io::SeekFrom::Start(0))
        .await
        .map_err(|e| e.to_string())?;
    let mut remaining = offset;
    let mut buf = vec![0u8; 256 * 1024];
    while remaining > 0 {
        let want = remaining.min(buf.len() as u64) as usize;
        let n = file.read(&mut buf[..want]).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("unexpected EOF while hashing partial file".into());
        }
        hasher.update(&buf[..n]);
        remaining -= n as u64;
    }
    Ok(())
}

async fn finish_incoming_file(
    s: &mut IncomingSession,
    file_id: u32,
    sha256: &str,
) -> Result<(), String> {
    let f = s
        .files
        .get_mut(&file_id)
        .ok_or_else(|| "unknown file id".to_string())?;
    let computed = f
        .hasher
        .take()
        .map(|h| crate::util::hex(h.finish().as_ref()))
        .unwrap_or_default();
    if computed != sha256.to_lowercase() {
        // Reset for a potential retransmission.
        f.file = None;
        f.received = 0;
        return Err("SHA-256 mismatch".into());
    }
    if let Some(file) = f.file.as_mut() {
        file.flush().await.map_err(|e| e.to_string())?;
        let _ = file.sync_all().await;
    }
    f.file = None;
    // Rename the partial file into place.
    let final_target = if f.final_path.exists() {
        unique_path(&f.final_path)
    } else {
        f.final_path.clone()
    };
    tokio::fs::rename(&f.part_path, &final_target)
        .await
        .map_err(|e| format!("finalize failed: {}", e))?;
    f.final_path = final_target;
    f.done = true;
    Ok(())
}

async fn cancel_incoming(state: &Arc<AppState>, s: &mut IncomingSession, reason: String) {
    for f in s.files.values() {
        if !f.done {
            let _ = tokio::fs::remove_file(&f.part_path).await;
        }
    }
    Meta::remove(state, &s.transfer_id);
    s.handle.set_status("cancelled");
    {
        let mut v = s.handle.view.write().unwrap();
        v.error = Some(reason.clone());
    }
    emit_transfer(state.emitter.as_ref(), &s.handle);
    let mut history = state.history.lock().unwrap();
    history.add(crate::history::entry_for(
        &s.handle,
        "cancelled",
        Some(reason),
    ));
}

async fn complete_incoming(state: &Arc<AppState>, s: &mut IncomingSession) {
    Meta::remove(state, &s.transfer_id);
    s.handle.set_status("completed");
    {
        let mut v = s.handle.view.write().unwrap();
        v.total_transferred = s.total_progress();
    }
    emit_transfer(state.emitter.as_ref(), &s.handle);
    {
        let mut history = state.history.lock().unwrap();
        history.add(crate::history::entry_for(&s.handle, "completed", None));
    }
    if state.config.read().unwrap().notifications_enabled {
        let tr = state.config.read().unwrap().language == "tr";
        let count = s.files.len();
        state.emitter.emit(AppEvent::Notify {
            title: if tr {
                "Dosya alma tamamlandı".to_string()
            } else {
                "Transfer complete".to_string()
            },
            body: if tr {
                format!("{} adet dosya {} cihazından alındı", count, s.peer_name)
            } else {
                format!(
                    "{} file{} received from {}",
                    count,
                    if count == 1 { "" } else { "s" },
                    s.peer_name
                )
            },
        });
    }
}

// ---------------------------------------------------------------------------
// Transfer request handling
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
async fn handle_transfer_request(
    state: &Arc<AppState>,
    session: &mut Option<IncomingSession>,
    frame_rx: &mut mpsc::Receiver<Frame>,
    out_tx: &mpsc::Sender<Message>,
    peer: &PeerInfo,
    transfer_id: String,
    resume: bool,
    files: Vec<FileMeta>,
    total_size: u64,
    note: Option<String>,
    ctrl_fwd: mpsc::UnboundedSender<Control>,
) -> Flow {
    // Security: never accept transfers from unpaired devices.
    if state.trusted(&peer.fingerprint).is_none() {
        log::info!(
            "rejecting transfer from unpaired device {} ({})",
            peer.name,
            crate::util::short_fp(&peer.fingerprint)
        );
        let _ = out_tx.try_send(Message::TransferResponse {
            transfer_id: transfer_id.clone(),
            accepted: false,
            reason: Some("pairing-required".into()),
            destination: None,
            resume: None,
        });
        state.emitter.emit(AppEvent::Toast {
            level: "warn".into(),
            message: format!(
                "Rejected a transfer from unpaired device \"{}\". Pair with it first.",
                peer.name
            ),
        });
        return Flow::Continue;
    }

    // Resume of a previously interrupted session?
    if resume {
        if let Some(meta) = Meta::load(state, &transfer_id) {
            match rebuild_session(state, peer, meta, note.clone()).await {
                Ok(s) => {
                    let resume_info: Vec<ResumeFile> = s
                        .files
                        .values()
                        .map(|f| ResumeFile {
                            file_id: f.id,
                            received: f.received,
                            done: f.done,
                        })
                        .collect();
                    let _ = out_tx.try_send(Message::TransferResponse {
                        transfer_id: transfer_id.clone(),
                        accepted: true,
                        reason: None,
                        destination: Some(s.dest_root.to_string_lossy().to_string()),
                        resume: Some(resume_info),
                    });
                    attach_control(&s.handle, ctrl_fwd.clone());
                    s.handle.set_status("inProgress");
                    emit_transfer(state.emitter.as_ref(), &s.handle);
                    *session = Some(s);
                    return Flow::Continue;
                }
                Err(e) => {
                    log::warn!("failed to rebuild session for resume: {}", e);
                    // Fall through to a fresh request.
                }
            }
        }
    }

    // Fresh request: ask the user unless auto-accept is enabled for trusted
    // devices. Unknown devices are always rejected above.
    let auto_accept = state.config.read().unwrap().auto_accept_trusted;
    let decision = if auto_accept {
        Some((true, state.default_save_dir()))
    } else {
        let (tx, rx) = tokio::sync::oneshot::channel();
        state.register_incoming_decision(&transfer_id, tx);
        let req_view = crate::views::IncomingRequestView {
            transfer_id: transfer_id.clone(),
            peer_id: peer.fingerprint.clone(),
            peer_name: peer.name.clone(),
            files: files
                .iter()
                .map(|f| crate::views::IncomingFileView {
                    name: f.path.clone(),
                    size: f.size,
                })
                .collect(),
            total_size,
            total_count: files.len() as u64,
            note: note.clone(),
            expires_at: now_ms() + REQUEST_TIMEOUT.as_millis() as u64,
        };
        state.emitter.emit(AppEvent::IncomingRequest { request: req_view });
        if state.config.read().unwrap().notifications_enabled {
            state.emitter.emit(AppEvent::Notify {
                title: "Incoming files".into(),
                body: format!(
                    "\"{}\" wants to send {} file{} ({})",
                    peer.name,
                    files.len(),
                    if files.len() == 1 { "" } else { "s" },
                    crate::util::human_bytes(total_size)
                ),
            });
        }

        let decision = wait_for_decision(state, frame_rx, out_tx, &transfer_id, rx).await;
        state.emitter.emit(AppEvent::IncomingResolved {
            transfer_id: transfer_id.clone(),
            accepted: decision.as_ref().map(|(a, _)| *a).unwrap_or(false),
        });
        decision
    };

    let Some((accepted, dest)) = decision else {
        let _ = out_tx.try_send(Message::TransferResponse {
            transfer_id: transfer_id.clone(),
            accepted: false,
            reason: Some("timeout".into()),
            destination: None,
            resume: None,
        });
        return Flow::Continue;
    };

    if !accepted {
        let _ = out_tx.try_send(Message::TransferResponse {
            transfer_id: transfer_id.clone(),
            accepted: false,
            reason: Some("rejected".into()),
            destination: None,
            resume: None,
        });
        return Flow::Continue;
    }

    match build_session(state, peer, &transfer_id, &files, &note, &dest, ctrl_fwd.clone()).await {
        Ok(s) => {
            let _ = out_tx.try_send(Message::TransferResponse {
                transfer_id: transfer_id.clone(),
                accepted: true,
                reason: None,
                destination: Some(s.dest_root.to_string_lossy().to_string()),
                resume: Some(Vec::new()),
            });
            s.handle.set_status("inProgress");
            emit_transfer(state.emitter.as_ref(), &s.handle);
            *session = Some(s);
            Flow::Continue
        }
        Err(e) => {
            let _ = out_tx.try_send(Message::TransferResponse {
                transfer_id: transfer_id.clone(),
                accepted: false,
                reason: Some(e.clone()),
                destination: None,
                resume: None,
            });
            Flow::Continue
        }
    }
}

fn attach_control(
    handle: &Arc<TransferHandle>,
    ctrl_fwd: mpsc::UnboundedSender<Control>,
) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    *handle.control.lock().unwrap() = Some(tx);
    // Forward local UI commands into the connection loop. Exits when the
    // handle's sender is replaced or the loop ends.
    tokio::spawn(async move {
        while let Some(cmd) = rx.recv().await {
            if ctrl_fwd.send(cmd).is_err() {
                break;
            }
        }
    });
}

/// Waits for the UI decision while servicing the connection.
async fn wait_for_decision(
    state: &Arc<AppState>,
    frame_rx: &mut mpsc::Receiver<Frame>,
    out_tx: &mpsc::Sender<Message>,
    transfer_id: &str,
    mut rx: tokio::sync::oneshot::Receiver<crate::state::IncomingDecision>,
) -> Option<(bool, String)> {
    let deadline = tokio::time::Instant::now() + REQUEST_TIMEOUT;
    loop {
        tokio::select! {
            decision = &mut rx => {
                match decision {
                    Ok(d) => break Some((
                        d.accepted,
                        d.destination.unwrap_or_else(|| state.default_save_dir()),
                    )),
                    Err(_) => break None,
                }
            }
            _ = tokio::time::sleep_until(deadline) => {
                state.pending_incoming.lock().unwrap().remove(transfer_id);
                break None;
            }
            frame = frame_rx.recv() => {
                match frame {
                    Some(Frame::Json(Message::Ping {})) => {
                        let _ = out_tx.try_send(Message::Pong {});
                    }
                    Some(Frame::Json(Message::Cancel { .. })) => {
                        state.pending_incoming.lock().unwrap().remove(transfer_id);
                        break None;
                    }
                    Some(_) => { /* unexpected during wait; ignore */ }
                    None => {
                        state.pending_incoming.lock().unwrap().remove(transfer_id);
                        break None;
                    }
                }
            }
        }
    }
}

async fn build_session(
    state: &Arc<AppState>,
    peer: &PeerInfo,
    transfer_id: &str,
    files: &[FileMeta],
    note: &Option<String>,
    dest: &str,
    ctrl_fwd: mpsc::UnboundedSender<Control>,
) -> Result<IncomingSession, String> {
    let dest_root = PathBuf::from(dest);
    tokio::fs::create_dir_all(&dest_root)
        .await
        .map_err(|e| format!("cannot create destination directory: {}", e))?;

    let mut map = HashMap::new();
    let mut file_views = Vec::new();
    let mut meta_files = Vec::new();
    for f in files {
        let rel = sanitize_rel_path(&f.path)?;
        let target = dest_root.join(&rel);
        if !is_within(&dest_root, &target) {
            return Err("invalid destination path".into());
        }
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| format!("cannot create subdirectory: {}", e))?;
        }
        let final_path = unique_path(&target);
        let part_path = PathBuf::from(format!(
            "{}.localdrop-part",
            final_path.to_string_lossy()
        ));
        meta_files.push(MetaFile {
            file_id: f.id,
            rel: rel.to_string_lossy().to_string(),
            final_path: final_path.to_string_lossy().to_string(),
            part_path: part_path.to_string_lossy().to_string(),
            size: f.size,
            received: 0,
            done: false,
        });
        map.insert(
            f.id,
            IncomingFile {
                id: f.id,
                rel: rel.to_string_lossy().to_string(),
                final_path,
                part_path,
                size: f.size,
                received: 0,
                done: false,
                file: None,
                hasher: None,
            },
        );
        file_views.push((f.id, f.path.clone(), f.size));
    }

    let handle = state.transfers.create(
        transfer_id.to_string(),
        Direction::In,
        peer.fingerprint.clone(),
        peer.name.clone(),
        file_views,
        note.clone(),
        Some(dest_root.to_string_lossy().to_string()),
    );
    attach_control(&handle, ctrl_fwd);

    let meta = Meta {
        transfer_id: transfer_id.to_string(),
        peer_id: peer.fingerprint.clone(),
        peer_name: peer.name.clone(),
        dest_root: dest_root.to_string_lossy().to_string(),
        note: note.clone(),
        files: meta_files,
        updated_at: now_ms(),
    };
    let s = IncomingSession {
        transfer_id: transfer_id.to_string(),
        peer_name: peer.name.clone(),
        dest_root,
        files: map,
        handle,
        meta,
        last_emit: std::time::Instant::now(),
        last_meta_save: std::time::Instant::now(),
    };
    s.meta.save(state);
    Ok(s)
}

async fn rebuild_session(
    state: &Arc<AppState>,
    peer: &PeerInfo,
    meta: Meta,
    note: Option<String>,
) -> Result<IncomingSession, String> {
    let dest_root = PathBuf::from(&meta.dest_root);
    let mut map = HashMap::new();
    let mut file_views = Vec::new();
    for f in &meta.files {
        map.insert(
            f.file_id,
            IncomingFile {
                id: f.file_id,
                rel: f.rel.clone(),
                final_path: PathBuf::from(&f.final_path),
                part_path: PathBuf::from(&f.part_path),
                size: f.size,
                received: f.received,
                done: f.done,
                file: None,
                hasher: None,
            },
        );
        file_views.push((f.file_id, f.rel.clone(), f.size));
    }
    let handle = state.transfers.create(
        meta.transfer_id.clone(),
        Direction::In,
        peer.fingerprint.clone(),
        peer.name.clone(),
        file_views,
        note.clone().or(meta.note.clone()),
        Some(meta.dest_root.clone()),
    );
    {
        let mut v = handle.view.write().unwrap();
        v.total_transferred = meta.files.iter().map(|f| f.received).sum();
        for f in &meta.files {
            if let Some(fv) = v.files.iter_mut().find(|fv| fv.id == f.file_id) {
                fv.transferred = f.received;
                fv.status = if f.done {
                    "done".into()
                } else {
                    "pending".into()
                };
            }
        }
    }
    Ok(IncomingSession {
        transfer_id: meta.transfer_id.clone(),
        peer_name: meta.peer_name.clone(),
        dest_root,
        files: map,
        handle,
        meta,
        last_emit: std::time::Instant::now(),
        last_meta_save: std::time::Instant::now(),
    })
}

// ---------------------------------------------------------------------------
// Pairing (responder role)
// ---------------------------------------------------------------------------

async fn handle_pairing_responder(
    state: &Arc<AppState>,
    frame_rx: &mut mpsc::Receiver<Frame>,
    out_tx: &mpsc::Sender<Message>,
    peer: &PeerInfo,
    eph: String,
) -> Flow {
    let keys = crate::pairing::PairingKeys::generate();
    let secrets = match keys.derive(&eph) {
        Ok(s) => s,
        Err(e) => {
            let _ = out_tx.try_send(Message::PairReject {
                reason: format!("bad pairing key: {}", e),
            });
            return Flow::Continue;
        }
    };
    if out_tx
        .send(Message::PairInitAck {
            eph: keys.public_base64(),
        })
        .await
        .is_err()
    {
        return Flow::Break;
    }

    // If we already trust this peer, acknowledge immediately without
    // prompting (the initiator is the side that needs assurance).
    if state.trusted(&peer.fingerprint).is_some() {
        let _ = out_tx.try_send(Message::PairAccept {});
        return Flow::Continue;
    }

    let pairing_id = uuid::Uuid::new_v4().to_string();
    state
        .emitter
        .emit(AppEvent::Pairing {
            pairing: crate::views::PairingEventView {
                pairing_id: pairing_id.clone(),
                phase: "enter-pin".into(),
                device_id: peer.fingerprint.clone(),
                device_name: peer.name.clone(),
                pin: None,
                code: Some(secrets.code.clone()),
                error: None,
            },
        });
    if state.config.read().unwrap().notifications_enabled {
        state.emitter.emit(AppEvent::Notify {
            title: "Pairing request".into(),
            body: format!(
                "Device \"{}\" wants to pair with this computer. Enter the PIN shown on its screen.",
                peer.name
            ),
        });
    }

    let (tx, mut rx) = tokio::sync::oneshot::channel();
    state.register_pairing_decision(&pairing_id, tx);

    let deadline = tokio::time::Instant::now() + PAIRING_TIMEOUT;
    let decision = loop {
        tokio::select! {
            d = &mut rx => {
                state.pending_pairings.lock().unwrap().remove(&pairing_id);
                break d.ok();
            }
            _ = tokio::time::sleep_until(deadline) => {
                state.pending_pairings.lock().unwrap().remove(&pairing_id);
                break None;
            }
            frame = frame_rx.recv() => {
                match frame {
                    Some(Frame::Json(Message::PairCancel {})) => {
                        state.pending_pairings.lock().unwrap().remove(&pairing_id);
                        break None;
                    }
                    Some(Frame::Json(Message::Ping {})) => {
                        let _ = out_tx.try_send(Message::Pong {});
                    }
                    Some(_) => {}
                    None => {
                        state.pending_pairings.lock().unwrap().remove(&pairing_id);
                        break None;
                    }
                }
            }
        }
    };

    let finish = |phase: &str, error: Option<String>| {
        state
            .emitter
            .emit(AppEvent::Pairing {
                pairing: crate::views::PairingEventView {
                    pairing_id: pairing_id.clone(),
                    phase: phase.into(),
                    device_id: peer.fingerprint.clone(),
                    device_name: peer.name.clone(),
                    pin: None,
                    code: None,
                    error,
                },
            });
    };

    match decision {
        Some(decision) => match decision.pin {
            Some(pin) if pin.trim() == secrets.pin => {
                state.trust_peer(&peer.fingerprint, &peer.name, &peer.platform);
                let _ = out_tx.try_send(Message::PairAccept {});
                finish("success", None);
                log::info!(
                    "paired with device {} ({})",
                    peer.name,
                    crate::util::short_fp(&peer.fingerprint)
                );
            }
            Some(_) => {
                let _ = out_tx.try_send(Message::PairReject {
                    reason: "incorrect PIN".into(),
                });
                finish("failed", Some("Incorrect PIN".into()));
            }
            None => {
                let _ = out_tx.try_send(Message::PairCancel {});
                finish("cancelled", None);
            }
        },
        None => {
            let _ = out_tx.try_send(Message::PairReject {
                reason: "pairing timed out".into(),
            });
            finish("failed", Some("Pairing timed out".into()));
        }
    }
    Flow::Continue
}
