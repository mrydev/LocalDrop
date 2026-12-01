//! Tauri IPC commands (the app's public API for the frontend).

use crate::config::Config;
use crate::events::AppEvent;
use crate::state::AppState;
use crate::views::{DeviceView, NetworkInfoView};
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_opener::OpenerExt as _;

type S<'a> = State<'a, std::sync::Arc<AppState>>;

// NOTE: every command is `async`. On Windows, Tauri runs *synchronous*
// commands directly on the UI thread (inside the WebView2 request handler);
// if one of them blocks, the whole window freezes. Async commands run on
// the Tokio runtime instead, so even a slow or blocked command can never
// hang the UI thread.
#[tauri::command]
pub async fn get_config(state: S<'_>) -> Result<Config, String> {
    Ok(state.config.read().unwrap().clone())
}

#[tauri::command]
pub async fn set_config(
    app: AppHandle,
    state: S<'_>,
    config: Config,
) -> Result<Config, String> {
    // Validate
    if config.device_name.trim().is_empty() {
        return Err("Device name cannot be empty".into());
    }
    if config.port == 0 {
        return Err("Invalid port".into());
    }
    if !matches!(config.language.as_str(), "en" | "tr") {
        return Err("Invalid language".into());
    }
    if !matches!(config.theme.as_str(), "system" | "light" | "dark") {
        return Err("Invalid theme".into());
    }

    let old = state.config.read().unwrap().clone();
    let port_changed = old.port != config.port;
    let name_changed = old.device_name != config.device_name;

    *state.config.write().unwrap() = config.clone();
    state.config.write().unwrap().save(&state.config_dir);

    // Side effects
    if old.start_with_windows != config.start_with_windows {
        let autostart = app.autolaunch();
        let result = if config.start_with_windows {
            autostart.enable()
        } else {
            autostart.disable()
        };
        if let Err(e) = result {
            log::warn!("autostart change failed: {}", e);
        }
    }
    if old.debug_logs != config.debug_logs {
        crate::logger::set_debug(config.debug_logs);
    }
    if name_changed {
        crate::discovery::refresh_mdns(&state);
    }
    if port_changed {
        state.emitter.emit(AppEvent::Toast {
            level: "info".into(),
            message: "Port changed. Restart LocalDrop for it to take effect.".into(),
        });
    }
    Ok(config)
}

#[tauri::command]
pub async fn get_devices(state: S<'_>) -> Result<Vec<DeviceView>, String> {
    let cfg = state.config.read().unwrap();
    Ok(state.registry.views(&cfg))
}

#[tauri::command]
pub async fn add_manual_device(
    state: tauri::State<'_, std::sync::Arc<AppState>>,
    host: String,
    port: Option<u16>,
) -> Result<DeviceView, String> {
    let port = port.unwrap_or(state.port);
    let (host, port) = crate::net::parse_host_port(&host, port);
    let addr = crate::discovery::resolve_host(&host, port)
        .ok_or_else(|| format!("cannot resolve \"{}\"", host))?;
    let peer = crate::handshake::probe((*state).clone(), addr)
        .await
        .map_err(|e| format!("cannot reach {}:{}: {}", host, port, e))?;
    {
        let mut cfg = state.config.write().unwrap();
        cfg.upsert_manual(&host, port, Some(peer.name.clone()), Some(peer.fingerprint.clone()));
        cfg.save(&state.config_dir);
    }
    state.registry.upsert(
        &peer.fingerprint,
        &peer.name,
        &peer.platform,
        &peer.version,
        addr,
        true,
    );
    state.registry.emit_devices(&state);
    state
        .registry
        .get(&peer.fingerprint)
        .ok_or_else(|| "device registration failed".into())
}

#[tauri::command]
pub async fn remove_manual_device(state: S<'_>, host: String, port: u16) -> Result<bool, String> {
    let mut cfg = state.config.write().unwrap();
    let removed = cfg.remove_manual(&host, port);
    if removed {
        cfg.save(&state.config_dir);
    }
    drop(cfg);
    state.registry.emit_devices(&state);
    Ok(removed)
}

#[tauri::command]
pub async fn unpair_device(state: S<'_>, device_id: String) -> Result<bool, String> {
    Ok(state.untrust_peer(&device_id))
}

#[tauri::command]
pub async fn start_pairing(
    state: tauri::State<'_, std::sync::Arc<AppState>>,
    device_id: String,
) -> Result<(), String> {
    let addr = state
        .registry
        .resolve(&device_id)
        .or_else(|| {
            // Manual device?
            let cfg = state.config.read().unwrap();
            cfg.manual_devices
                .iter()
                .find(|m| m.fingerprint.as_deref() == Some(device_id.as_str()))
                .and_then(|m| crate::discovery::resolve_host(&m.host, m.port))
        })
        .ok_or_else(|| "device is not online".to_string())?;
    let state = (*state).clone();
    tauri::async_runtime::spawn(async move {
        crate::sender::run_pairing_only(state, addr, &device_id).await;
    });
    Ok(())
}

#[tauri::command]
pub async fn pairing_respond(state: S<'_>, pairing_id: String, pin: String) -> Result<bool, String> {
    Ok(state.respond_pairing(&pairing_id, Some(pin)))
}

#[tauri::command]
pub async fn pairing_cancel(state: S<'_>, pairing_id: String) -> Result<bool, String> {
    Ok(state.cancel_pairing(&pairing_id))
}

#[tauri::command]
pub async fn send_files(
    state: tauri::State<'_, std::sync::Arc<AppState>>,
    device_id: String,
    paths: Vec<String>,
    note: Option<String>,
) -> Result<String, String> {
    if paths.is_empty() {
        return Err("no files selected".into());
    }
    let (addr, peer_id, peer_name) = state
        .registry
        .resolve(&device_id)
        .map(|a| {
            let name = state
                .registry
                .get(&device_id)
                .map(|d| d.name)
                .unwrap_or_else(|| "Device".into());
            (a, device_id.clone(), name)
        })
        .or_else(|| {
            let cfg = state.config.read().unwrap();
            cfg.manual_devices
                .iter()
                .find(|m| m.fingerprint.as_deref() == Some(device_id.as_str()))
                .and_then(|m| {
                    crate::discovery::resolve_host(&m.host, m.port).map(|a| {
                        (
                            a,
                            device_id.clone(),
                            m.name.clone().unwrap_or_else(|| "Device".into()),
                        )
                    })
                })
        })
        .ok_or_else(|| {
            "Device is offline or unknown. Add it manually by IP address.".to_string()
        })?;

    let files = crate::sender::prepare_files(&paths)?;
    let total: u64 = files.iter().map(|f| f.size).sum();
    log::info!(
        "sending {} files ({}) to {} at {}",
        files.len(),
        crate::util::human_bytes(total),
        peer_name,
        addr
    );
    let transfer_id = uuid::Uuid::new_v4().to_string();
    let spec = crate::sender::OutgoingSpec {
        peer_id,
        peer_name,
        addr,
        files,
        note,
        force_resume: false,
    };
    let state = (*state).clone();
    let tid = transfer_id.clone();
    tauri::async_runtime::spawn(async move {
        crate::sender::run_outgoing(state, spec, tid).await;
    });
    Ok(transfer_id)
}

#[tauri::command]
pub async fn respond_incoming(
    state: S<'_>,
    transfer_id: String,
    accepted: bool,
    destination: Option<String>,
) -> Result<bool, String> {
    // A user-picked destination becomes the default for the next transfer.
    if accepted {
        if let Some(dir) = destination.as_deref().filter(|d| !d.trim().is_empty()) {
            state.remember_destination(dir);
        }
    }
    Ok(state.respond_incoming(&transfer_id, accepted, destination))
}

#[tauri::command]
pub async fn pause_transfer(state: S<'_>, transfer_id: String) -> Result<bool, String> {
    let handle = state
        .transfers
        .get(&transfer_id)
        .ok_or("transfer not found")?;
    Ok(handle.send_control(crate::transfer::Control::Pause))
}

#[tauri::command]
pub async fn resume_transfer(state: S<'_>, transfer_id: String) -> Result<bool, String> {
    let handle = state
        .transfers
        .get(&transfer_id)
        .ok_or("transfer not found")?;
    Ok(handle.send_control(crate::transfer::Control::Resume))
}

#[tauri::command]
pub async fn cancel_transfer(state: S<'_>, transfer_id: String) -> Result<bool, String> {
    let handle = state
        .transfers
        .get(&transfer_id)
        .ok_or("transfer not found")?;
    handle.set_status("cancelling");
    Ok(handle.send_control(crate::transfer::Control::Cancel))
}

#[tauri::command]
pub async fn clear_finished_transfers(state: S<'_>) -> Result<usize, String> {
    Ok(state.transfers.remove_terminal())
}

#[tauri::command]
pub async fn get_transfers(state: S<'_>) -> Result<Vec<crate::views::TransferView>, String> {
    Ok(state.transfers.list())
}

#[tauri::command]
pub async fn get_history(state: S<'_>) -> Result<Vec<crate::views::HistoryEntry>, String> {
    Ok(state.history.lock().unwrap().list())
}

#[tauri::command]
pub async fn clear_history(state: S<'_>) -> Result<(), String> {
    state.history.lock().unwrap().clear();
    Ok(())
}

#[tauri::command]
pub async fn get_stats(state: S<'_>) -> Result<crate::views::StatsView, String> {
    Ok(state.stats_view())
}

#[tauri::command]
pub async fn get_network_info(state: S<'_>) -> Result<NetworkInfoView, String> {
    Ok(NetworkInfoView {
        hostname: state.device_name(),
        device_id: state.identity.fingerprint.clone(),
        interfaces: crate::net::interfaces(),
        port: state.port,
        server_running: state.server_running.load(std::sync::atomic::Ordering::Relaxed),
        mdns_running: state.mdns_running.load(std::sync::atomic::Ordering::Relaxed),
        trusted_count: state.config.read().unwrap().trusted_devices.len(),
    })
}

#[tauri::command]
pub async fn ping_device(
    state: tauri::State<'_, std::sync::Arc<AppState>>,
    device_id: String,
) -> Result<f64, String> {
    let addr = state
        .registry
        .resolve(&device_id)
        .ok_or_else(|| "device is offline".to_string())?;
    let start = std::time::Instant::now();
    crate::handshake::probe((*state).clone(), addr).await?;
    Ok(start.elapsed().as_secs_f64() * 1000.0)
}

#[tauri::command]
pub async fn open_logs_folder(app: AppHandle) -> Result<(), String> {
    let path = crate::logger::log_path()
        .ok_or("logging not initialized")?
        .parent()
        .map(|p| p.to_path_buf())
        .ok_or("no log folder")?;
    app.opener()
        .open_path(path.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_downloads_folder(app: AppHandle, state: S<'_>) -> Result<(), String> {
    let dir = state.download_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_path(app: AppHandle, path: String) -> Result<(), String> {
    app.opener()
        .open_path(path, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
