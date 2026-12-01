//! TCP + TLS server accepting incoming LocalDrop connections.

use crate::handshake::{exchange_hello, PeerInfo};
use crate::state::AppState;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

pub async fn run_server(state: Arc<AppState>) {
    let port = state.port;
    let listener = match TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))).await {
        Ok(l) => l,
        Err(e) => {
            log::error!("cannot listen on TCP port {}: {}", port, e);
            state.emitter.emit(crate::events::AppEvent::Toast {
                level: "error".into(),
                message: format!(
                    "Cannot receive files: port {} is already in use ({}). \
                     Change the port in Settings or close the other application.",
                    port, e
                ),
            });
            return;
        }
    };
    run_server_on(state, listener).await;
}

/// Runs the accept loop on an already-bound listener (lets tests reserve
/// their port atomically).
pub async fn run_server_on(state: Arc<AppState>, listener: TcpListener) {
    let port = listener
        .local_addr()
        .map(|a| a.port())
        .unwrap_or(state.port);
    state.server_running.store(true, Ordering::Relaxed);
    log::info!("transfer server listening on TCP {}", port);

    loop {
        let (tcp, remote) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                log::warn!("accept error: {}", e);
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            }
        };
        let _ = tcp.set_nodelay(true);
        crate::handshake::configure_accepted(&tcp);
        let state = state.clone();
        tokio::spawn(async move {
            let acceptor = match crate::secure::acceptor(&state.identity) {
                Ok(a) => a,
                Err(e) => {
                    log::error!("tls acceptor: {}", e);
                    return;
                }
            };
            let tls_stream = match tokio::time::timeout(
                Duration::from_secs(15),
                acceptor.accept(tcp),
            )
            .await
            {
                Ok(Ok(s)) => s,
                Ok(Err(e)) => {
                    log::debug!("tls accept from {} failed: {}", remote, e);
                    return;
                }
                Err(_) => {
                    log::debug!("tls accept from {} timed out", remote);
                    return;
                }
            };
            let mut tls_stream = tokio_rustls::TlsStream::Server(tls_stream);
            let peer: PeerInfo = match exchange_hello(&mut tls_stream, &state).await {
                Ok(p) => p,
                Err(e) => {
                    log::debug!("handshake with {} failed: {}", remote, e);
                    return;
                }
            };
            log::info!(
                "connection from {} ({}) at {}",
                peer.name,
                crate::util::short_fp(&peer.fingerprint),
                remote
            );
            // Register/refresh the device with its real listening port.
            let peer_addr = SocketAddr::new(remote.ip(), peer.port);
            state
                .registry
                .upsert(&peer.fingerprint, &peer.name, &peer.platform, &peer.version, peer_addr, false);
            state.registry.emit_devices(&state);

            // Handle the connection (the enum-wrapped stream is moved in).
            crate::receiver::handle_connection(state, tls_stream, peer).await;
        });
    }
}
