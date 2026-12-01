//! LocalDrop - local network file transfer for Windows.
//! Tauri application entry point and module wiring.

pub mod commands;
pub mod config;
pub mod discovery;
pub mod events;
pub mod handshake;
pub mod history;
pub mod identity;
pub mod logger;
pub mod net;
pub mod pairing;
pub mod protocol;
pub mod receiver;
pub mod secure;
pub mod sender;
pub mod server;
pub mod state;
pub mod transfer;
pub mod tray;
pub mod util;
pub mod views;

use events::{AppEvent, TauriEmitter};
use state::AppState;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::Manager;

pub fn run() {
    secure::install_default_provider();

    // Port override (CLI --port=NNNN or LOCALDROP_PORT env) for running
    // multiple instances on one machine. Parsed before the builder so the
    // single-instance guard can be skipped for deliberate multi-instance
    // test runs.
    let mut port_override: Option<u16> = None;
    for arg in std::env::args().skip(1) {
        if let Some(v) = arg.strip_prefix("--port=") {
            port_override = v.parse().ok();
        }
    }
    if port_override.is_none() {
        port_override = std::env::var("LOCALDROP_PORT")
            .ok()
            .and_then(|v| v.parse().ok());
    }

    let mut builder = tauri::Builder::default();
    if port_override.is_none() {
        // Prevent accidental double launches (which fight over the port):
        // a second start just focuses the existing window.
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            let handle = app.handle().clone();

            let config_dir = handle
                .path()
                .app_config_dir()
                .expect("cannot resolve config directory");
            std::fs::create_dir_all(&config_dir).expect("cannot create config directory");

            let initial_config = config::Config::load(&config_dir);
            logger::init(config_dir.clone(), initial_config.debug_logs);
            logger::install();
            // Windowed apps lose stderr: capture panics into the log file so
            // deadlocks/poisoned locks are diagnosable.
            std::panic::set_hook(Box::new(|info| {
                log::error!(
                    "[PANIC] thread={:?}: {}",
                    std::thread::current().name().unwrap_or("<unnamed>"),
                    info
                );
            }));
            log::info!(
                "LocalDrop v{} starting (config dir: {})",
                env!("CARGO_PKG_VERSION"),
                config_dir.display()
            );

            let effective_port = port_override.unwrap_or(initial_config.port);
            let emitter: Arc<dyn events::Emitter> =
                Arc::new(TauriEmitter { app: handle.clone() });
            let state = state::build_node(config_dir.clone(), emitter.clone(), effective_port)
                .map_err(|e| format!("initialization failed: {}", e))?;

            // Apply autostart at launch.
            {
                let enabled = state.config.read().unwrap().start_with_windows;
                if enabled {
                    use tauri_plugin_autostart::ManagerExt as _;
                    if let Err(e) = app.autolaunch().enable() {
                        log::warn!("autostart enable failed: {}", e);
                    }
                }
            }

            // Convert stale incoming-transfer metadata into history entries.
            receiver::sweep_stale_metas(&state);

            app.manage(state.clone());

            // Services
            tauri::async_runtime::spawn(server::run_server(state.clone()));
            tauri::async_runtime::spawn(discovery::run_discovery(state.clone()));

            // Stats ticker
            {
                let state = state.clone();
                tauri::async_runtime::spawn(async move {
                    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(2));
                    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                    loop {
                        ticker.tick().await;
                        state
                            .emitter
                            .emit(AppEvent::Stats { stats: state.stats_view() });
                    }
                });
            }

            // System tray
            tray::setup_tray(app.handle())?;

            // Ensure the main window is shown (hidden start support).
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
            }

            log::info!(
                "LocalDrop ready: device {} listening on TCP/UDP {} (server: {})",
                state.identity.fingerprint,
                effective_port,
                state.server_running.load(Ordering::Relaxed)
            );
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let state = app.state::<Arc<AppState>>();
                let close_to_tray = state.config.read().unwrap().close_to_tray;
                if close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::set_config,
            commands::get_devices,
            commands::add_manual_device,
            commands::remove_manual_device,
            commands::unpair_device,
            commands::start_pairing,
            commands::pairing_respond,
            commands::pairing_cancel,
            commands::send_files,
            commands::respond_incoming,
            commands::pause_transfer,
            commands::resume_transfer,
            commands::cancel_transfer,
            commands::clear_finished_transfers,
            commands::get_transfers,
            commands::get_history,
            commands::clear_history,
            commands::get_stats,
            commands::get_network_info,
            commands::ping_device,
            commands::open_logs_folder,
            commands::open_downloads_folder,
            commands::open_path,
            commands::get_version,
        ])
        .run(tauri::generate_context!())
        .expect("error while running LocalDrop");
}
