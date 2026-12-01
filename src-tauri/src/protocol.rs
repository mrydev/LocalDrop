//! LocalDrop wire protocol.
//!
//! Transport: TCP + TLS 1.3 (rustls). All messages are exchanged inside
//! length-prefixed frames:
//!
//! ```text
//! [ u32 LE payload_len ][ u8 kind ][ payload ]
//!   kind 0 = JSON control message (serde_json of `Message`)
//!   kind 1 = raw file data chunk
//! ```

use serde::{Deserialize, Serialize};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const KIND_JSON: u8 = 0;
pub const KIND_DATA: u8 = 1;

/// Hard cap for any frame payload (guards against corrupted streams).
pub const MAX_FRAME: u32 = 16 * 1024 * 1024;
/// File data chunk size used by the sender.
pub const CHUNK_SIZE: usize = 256 * 1024;

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct FileMeta {
    pub id: u32,
    /// Relative path (may contain '/' separators for folder sends).
    pub path: String,
    pub size: u64,
    pub modified: Option<u64>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ResumeFile {
    pub file_id: u32,
    pub received: u64,
    pub done: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(tag = "type")]
pub enum Message {
    /// First message on every connection, both directions.
    Hello {
        device_id: String,
        name: String,
        platform: String,
        version: String,
        port: u16,
    },
    /// Pairing, initiator (A) -> responder (B). Carries an ephemeral X25519 public key (base64).
    PairInit { eph: String },
    /// Pairing, B -> A.
    PairInitAck { eph: String },
    /// Pairing, B -> A after the user entered the correct PIN.
    PairAccept {},
    /// Pairing, B -> A when the entered PIN was wrong.
    PairReject { reason: String },
    /// Pairing cancelled by either side.
    PairCancel {},
    TransferRequest {
        transfer_id: String,
        resume: bool,
        files: Vec<FileMeta>,
        total_size: u64,
        note: Option<String>,
    },
    TransferResponse {
        transfer_id: String,
        accepted: bool,
        reason: Option<String>,
        destination: Option<String>,
        resume: Option<Vec<ResumeFile>>,
    },
    FileStart {
        transfer_id: String,
        file_id: u32,
        path: String,
        size: u64,
        /// Byte offset this stream starts at (resume support).
        offset: u64,
    },
    FileEnd {
        transfer_id: String,
        file_id: u32,
        sha256: String,
    },
    FileAck {
        transfer_id: String,
        file_id: u32,
        ok: bool,
        error: Option<String>,
    },
    Pause { transfer_id: String },
    Resume { transfer_id: String },
    Cancel {
        transfer_id: String,
        reason: Option<String>,
    },
    /// Receiver -> sender: per-file received byte counts for resuming.
    ResumeInfo {
        transfer_id: String,
        files: Vec<ResumeFile>,
    },
    /// Receiver -> sender: everything verified and written.
    Complete { transfer_id: String },
    Error {
        transfer_id: Option<String>,
        message: String,
    },
    Ping {},
    Pong {},
}

#[derive(Debug)]
pub enum Frame {
    Json(Message),
    Data(Vec<u8>),
}

#[derive(Debug)]
pub enum ProtocolError {
    Io(io::Error),
    Corrupted(String),
    Serialize(serde_json::Error),
}

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProtocolError::Io(e) => write!(f, "connection error: {}", e),
            ProtocolError::Corrupted(s) => write!(f, "protocol violation: {}", s),
            ProtocolError::Serialize(e) => write!(f, "serialization error: {}", e),
        }
    }
}

impl From<io::Error> for ProtocolError {
    fn from(e: io::Error) -> Self {
        ProtocolError::Io(e)
    }
}

impl From<serde_json::Error> for ProtocolError {
    fn from(e: serde_json::Error) -> Self {
        ProtocolError::Serialize(e)
    }
}

/// Reads a single frame (header + payload).
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> Result<Frame, ProtocolError> {
    let mut header = [0u8; 5];
    r.read_exact(&mut header).await?;
    let len = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let kind = header[4];
    if len == 0 || len > MAX_FRAME {
        return Err(ProtocolError::Corrupted(format!("bad frame length {}", len)));
    }
    let mut payload = vec![0u8; len as usize];
    r.read_exact(&mut payload).await?;
    match kind {
        KIND_JSON => {
            let msg: Message = serde_json::from_slice(&payload)?;
            Ok(Frame::Json(msg))
        }
        KIND_DATA => Ok(Frame::Data(payload)),
        k => Err(ProtocolError::Corrupted(format!("unknown frame kind {}", k))),
    }
}

/// Writes a single frame.
///
/// NOTE: the trailing `flush()` is load-bearing. On a TLS stream,
/// `write_all` only hands plaintext to the rustls session; the encrypted
/// records of the *last* write are not pushed to the socket until the next
/// poll_write or an explicit flush. Without it, the final frames of a
/// transfer (the last partial chunk + FileEnd) can sit in the TLS session
/// buffer forever: the receiver waits for bytes that were "written" but
/// never sent, while the sender waits for the FileAck that never comes.
pub async fn write_frame<W: AsyncWrite + Unpin>(
    w: &mut W,
    kind: u8,
    payload: &[u8],
) -> Result<(), ProtocolError> {
    let len = payload.len() as u32;
    if len == 0 || len > MAX_FRAME {
        return Err(ProtocolError::Corrupted(format!("bad outgoing length {}", len)));
    }
    let mut header = [0u8; 5];
    header[0..4].copy_from_slice(&len.to_le_bytes());
    header[4] = kind;
    w.write_all(&header).await?;
    w.write_all(payload).await?;
    w.flush().await?;
    Ok(())
}

pub async fn write_message<W: AsyncWrite + Unpin>(
    w: &mut W,
    msg: &Message,
) -> Result<(), ProtocolError> {
    let payload = serde_json::to_vec(msg)?;
    write_frame(w, KIND_JSON, &payload).await
}

pub async fn write_data<W: AsyncWrite + Unpin>(
    w: &mut W,
    data: &[u8],
) -> Result<(), ProtocolError> {
    write_frame(w, KIND_DATA, data).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frame_roundtrip() {
        let mut buf: Vec<u8> = Vec::new();
        let msg = Message::FileStart {
            transfer_id: "t1".into(),
            file_id: 3,
            path: "a/b.txt".into(),
            size: 42,
            offset: 0,
        };
        write_message(&mut buf, &msg).await.unwrap();
        write_data(&mut buf, b"hello world").await.unwrap();
        // Read back
        let mut cur = std::io::Cursor::new(buf);
        match read_frame(&mut cur).await.unwrap() {
            Frame::Json(Message::FileStart {
                transfer_id,
                file_id,
                path,
                size,
                offset,
            }) => {
                assert_eq!(transfer_id, "t1");
                assert_eq!(file_id, 3);
                assert_eq!(path, "a/b.txt");
                assert_eq!(size, 42);
                assert_eq!(offset, 0);
            }
            other => panic!("wrong frame: {:?}", other),
        }
        match read_frame(&mut cur).await.unwrap() {
            Frame::Data(d) => assert_eq!(d, b"hello world"),
            other => panic!("wrong frame: {:?}", other),
        }
        assert!(read_frame(&mut cur).await.is_err());
    }

    #[tokio::test]
    async fn json_enums() {
        // Verify tag serialization round-trips for every variant we rely on.
        let msgs = vec![
            Message::Hello {
                device_id: "d".into(),
                name: "n".into(),
                platform: "windows".into(),
                version: "1".into(),
                port: 53310,
            },
            Message::TransferRequest {
                transfer_id: "t".into(),
                resume: false,
                files: vec![FileMeta {
                    id: 1,
                    path: "x".into(),
                    size: 1,
                    modified: None,
                }],
                total_size: 1,
                note: None,
            },
            Message::Pause {
                transfer_id: "t".into(),
            },
        ];
        for m in &msgs {
            let s = serde_json::to_string(m).unwrap();
            let back: Message = serde_json::from_str(&s).unwrap();
            let s2 = serde_json::to_string(&back).unwrap();
            assert_eq!(s, s2);
        }
    }
}
