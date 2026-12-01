//! Connection establishment shared by the sender, server and probes.

use crate::protocol::{read_frame, write_message, Frame, Message};
use crate::state::AppState;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

#[derive(Clone, Debug)]
pub struct PeerInfo {
    /// Certificate fingerprint (device id).
    pub fingerprint: String,
    pub name: String,
    pub platform: String,
    pub version: String,
    pub port: u16,
}

/// An established connection: the TLS stream plus a duplicated handle to
/// the underlying TCP socket that can force-close everything when the
/// session goes away.
pub struct Connection {
    pub tls: tokio_rustls::TlsStream<TcpStream>,
    pub peer: PeerInfo,
    /// Duplicate of the TCP socket; shutting it down tears the connection
    /// down even if a reader task still holds the read half.
    pub shutdown_sock: TcpStream,
}

fn configure_socket(tcp: &TcpStream) {
    let _ = tcp.set_nodelay(true);
    // Detect dead peers (cable pull, router reboot) within ~15s.
    let sock = socket2::SockRef::from(tcp);
    let keepalive = socket2::TcpKeepalive::new()
        .with_time(Duration::from_secs(15))
        .with_interval(Duration::from_secs(5));
    let _ = sock.set_tcp_keepalive(&keepalive);
}

/// Applies socket tuning to an accepted connection.
pub fn configure_accepted(tcp: &TcpStream) {
    configure_socket(tcp);
}

/// Connects to `addr` and performs the TLS + Hello handshake.
pub async fn connect(state: &Arc<AppState>, addr: SocketAddr) -> Result<Connection, String> {
    let tcp = tokio::time::timeout(Duration::from_secs(8), TcpStream::connect(addr))
        .await
        .map_err(|_| format!("connection to {} timed out", addr))?
        .map_err(|e| format!("connection to {} failed: {}", addr, e))?;
    configure_socket(&tcp);
    // Duplicate the socket handle so the connection can be force-closed
    // later even if a reader task still holds the stream.
    let std_stream = tcp
        .into_std()
        .map_err(|e| format!("cannot export socket: {}", e))?;
    let std_dup = std_stream
        .try_clone()
        .map_err(|e| format!("cannot duplicate socket: {}", e))?;
    let tcp = TcpStream::from_std(std_stream)
        .map_err(|e| format!("cannot import socket: {}", e))?;
    let shutdown_sock = TcpStream::from_std(std_dup)
        .map_err(|e| format!("cannot import socket: {}", e))?;

    let connector = crate::secure::connector(&state.identity)?;
    let server_name = rustls_pki_types::ServerName::try_from(addr.ip().to_string())
        .map_err(|e| format!("invalid server name: {}", e))?;
    let tls = tokio::time::timeout(Duration::from_secs(10), connector.connect(server_name, tcp))
        .await
        .map_err(|_| "TLS handshake timed out".to_string())?
        .map_err(|e| format!("TLS handshake failed: {}", e))?;

    let mut tls = tokio_rustls::TlsStream::Client(tls);
    let peer = exchange_hello(&mut tls, state).await?;
    Ok(Connection {
        tls,
        peer,
        shutdown_sock,
    })
}

/// Sends our Hello and reads the peer's Hello.
pub async fn exchange_hello(
    stream: &mut tokio_rustls::TlsStream<TcpStream>,
    state: &Arc<AppState>,
) -> Result<PeerInfo, String> {
    let fingerprint = crate::secure::peer_fingerprint(stream)
        .ok_or_else(|| "peer did not present a certificate".to_string())?;
    let our = Message::Hello {
        device_id: state.identity.fingerprint.clone(),
        name: state.device_name(),
        platform: "windows".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        port: state.port,
    };
    write_message(stream, &our).await.map_err(|e| e.to_string())?;
    let frame = tokio::time::timeout(Duration::from_secs(10), read_frame(stream))
        .await
        .map_err(|_| "hello timeout".to_string())?
        .map_err(|e| e.to_string())?;
    match frame {
        Frame::Json(Message::Hello {
            device_id,
            name,
            platform,
            version,
            port,
        }) => {
            if device_id != fingerprint {
                return Err("peer identity mismatch between certificate and hello".into());
            }
            Ok(PeerInfo {
                fingerprint,
                name,
                platform,
                version,
                port,
            })
        }
        _ => Err("expected hello message".into()),
    }
}

/// Quick connectivity probe: connect, handshake, disconnect.
pub async fn probe(state: Arc<AppState>, addr: SocketAddr) -> Result<PeerInfo, String> {
    let mut conn = connect(&state, addr).await?;
    let _ = conn.shutdown_sock.shutdown().await;
    Ok(conn.peer)
}
