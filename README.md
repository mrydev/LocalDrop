# LocalDrop

[![CI](https://github.com/mrydev/LocalDrop/actions/workflows/ci.yml/badge.svg)](https://github.com/mrydev/LocalDrop/actions/workflows/ci.yml)

**LocalDrop** is a production-ready Windows desktop application for transferring files directly between computers on the same local network — Wi-Fi or Ethernet. No cloud, no servers, no internet access, no accounts.

Built with **Rust + Tauri 2 + React + TypeScript + Tailwind CSS**, it uses **TCP with TLS 1.3** for encrypted transfers, **UDP broadcast + mDNS** for automatic device discovery, and **SHA-256** for end-to-end file integrity verification.

---

## Table of Contents

1. [Features](#features)
2. [Screenshots](#screenshots)
3. [System Requirements](#system-requirements)
4. [Installation](#installation)
5. [Quick Start](#quick-start)
6. [How Pairing Works](#how-pairing-works)
7. [Security Model](#security-model)
8. [The Transfer Protocol](#the-transfer-protocol)
9. [Building from Source](#building-from-source)
10. [Testing](#testing)
11. [Architecture Overview](#architecture-overview)
12. [Configuration Reference](#configuration-reference)
13. [Network Troubleshooting](docs/NETWORK-TROUBLESHOOTING.md)
14. [FAQ](#faq)
15. [License](#license)

---

## Features

### Discovery
- **Automatic discovery** of other LocalDrop devices on the LAN (UDP broadcast + mDNS, dual-engine).
- Shows **computer names, IP addresses and online/offline status**; offline devices are remembered.
- **Manual IP connection** for networks where broadcast/multicast is blocked.
- **Automatic reconnection**: temporary network interruptions are survived — senders retry with backoff and resume exactly where the transfer stopped.

### Pairing & Trust
- **Secure device pairing** with a 6-digit PIN derived from an ephemeral **X25519 key exchange**.
- **Trusted device list** persisted per device; unpair any time from Settings.
- Unknown devices are **always rejected** until paired — no exceptions.

### File Transfer
- Send **files, multiple files, and entire folders** (structure preserved).
- **Drag & drop** from Windows Explorer anywhere onto the app.
- **Files larger than 50 GB** — everything is streamed in 256 KB chunks; nothing is buffered in RAM.
- **Pause / resume / cancel** any transfer, from either side.
- **Resume after interruption** — partial files and byte offsets are persisted; on reconnect the transfer continues and the SHA-256 still covers the *whole* file.
- **Multiple simultaneous transfers** to/from multiple devices.
- **Duplicate filename handling** — `report.txt` becomes `report (1).txt` instead of overwriting.
- **SHA-256 verification** of every file, computed on-the-fly on both ends.
- **Speed limit** (configurable, global, token-bucket based) so transfers don't saturate the link.
- Real-time **percentage, current speed, average speed, transferred bytes, total size and ETA**.

### Receiving
- **Windows toast notification** with sender name, file count and size.
- **Accept / Reject** prompt with per-transfer **destination directory selection**.
- Optional **auto-accept for trusted devices** (off by default; unknown devices always require approval).
- Received files never auto-execute.

### Application
- Premium **Windows 11-inspired UI** with dark/light/system themes and smooth animations.
- **System tray** with close-to-tray; **start with Windows** optional.
- **Turkish and English** interface.
- **Transfer history** with filters; **network diagnostics** page; **file logging** with rotation.
- Low RAM/CPU: fully asynchronous I/O (Tokio), zero-copy-ish streaming design.

---

## System Requirements

| Requirement | Detail |
|---|---|
| OS | Windows 10 (1809+) / Windows 11, x64 |
| Runtime | None — WebView2 is bundled/included with Windows 10/11 |
| Network | Any LAN: Wi-Fi or Ethernet. Internet is *not* required. |
| Firewall | LocalDrop must be allowed on **private networks** (the installer requests this) |

## Installation

See **[docs/INSTALL.md](docs/INSTALL.md)** for step-by-step instructions. In short:

1. Download **`LocalDrop_1.0.0_x64-setup.exe`** from the [**Releases**](../../releases) page and run it.
2. Launch LocalDrop. Allow it through the Windows Firewall when prompted (private networks).
3. Do the same on the other computer(s) on your network.

A portable single-file executable (`LocalDrop.exe`) is also available on the Releases page (no installer needed — just run it).

## Quick Start

1. **Launch LocalDrop on two computers** connected to the same network.
2. Both appear under **Devices** within a few seconds.
3. Click **Pair** on one device. A 6-digit PIN appears on the *initiating* computer.
4. Type that PIN on the *other* computer when prompted. Both devices are now trusted.
5. Drag files (or a folder) onto the **Send Files** page, pick the target device, press **Send**.
6. The receiver gets a notification and an Accept/Reject prompt. Accept — done. ✅

> Tip: enable *“Auto-accept from trusted devices”* in Settings to skip step 6 for paired devices.

---

## How Pairing Works

LocalDrop's pairing is designed to be simple *and* cryptographically meaningful:

1. Device **A** (the initiator) and device **B** (the responder) each generate an **ephemeral X25519 key pair** over their established TLS connection.
2. Both sides derive the same shared secret via Diffie-Hellman: `h = SHA-256(x25519(a, B) )`.
3. The 6-digit **PIN** and a short **confirmation code** are derived from `h`:
   - `PIN = 6 decimal digits from h[0..4]`
   - `code = 8 hex chars from h[4..8]`
4. A displays the PIN; the user types it into B. B compares it to its own derivation.
5. An on-path attacker relaying between two separate TLS sessions would compute *different* shared secrets on each hop, so the typed PIN cannot match on B — the relay is detected. The confirmation code shown on both devices provides an additional visual check.
6. On success, each side stores the other's **certificate fingerprint** (SHA-256 of the DER certificate) in its trusted list.

## Security Model

| Property | Implementation |
|---|---|
| Transport encryption | TLS 1.3 (rustls + ring), self-signed certificates pinned by fingerprint |
| Device identity | SHA-256 fingerprint of each device's persistent Ed25519 certificate |
| Authentication | PIN pairing (X25519-derived, see above) + fingerprint trust list |
| Path traversal protection | Incoming paths are sanitized: `..`, absolute paths, drive letters and reserved names are rejected; final paths are verified to remain inside the destination directory |
| Filename validation | Illegal Windows characters replaced, length capped, reserved DOS device names defused |
| Unknown senders | Always rejected with a `pairing-required` response |
| Received files | Never executed or opened automatically |
| Trust on the PIN relay edge case | LocalDrop's PIN is derived from an end-to-end DH exchange, which protects the *responder* against relays. The initiator additionally relies on TOFU (trust-on-first-use) of the peer certificate, the same model used by LocalSend and Bluetooth pairing. The confirmation code displayed on both devices lets cautious users detect a relay visually. |

## The Transfer Protocol

All traffic flows over **TCP port 53310** (configurable) wrapped in TLS 1.3. Discovery uses **UDP 53310 broadcasts + mDNS** (`_localdrop._tcp.local.`).

Frames: `[u32 LE length][u8 kind][payload]` where kind `0` = JSON control message, `1` = raw file data (256 KB chunks).

```
A (sender)                                 B (receiver)
   │── Hello {id, name, port} ────────────────►│   (both directions)
   │◄────────────────── Hello ─────────────────│
   │                                          │
   │── PairInit {ephemeral pub} ──────────────►│   (only if unpaired)
   │◄──────────── PairInitAck {ephemeral pub} ─│
   │   [A displays PIN, user types it on B]    │
   │◄──────────────── PairAccept ──────────────│
   │                                          │
   │── TransferRequest {files, sizes, note} ──►│
   │                                          │   [user accepts / auto-accept]
   │◄───── TransferResponse {accepted, resume}─│
   │                                          │
   │── FileStart {id, path, size, offset} ────►│
   │── Data (256 KB chunks, streamed) ────────►│   (SHA-256 computed on the fly)
   │── FileEnd {sha256} ──────────────────────►│
   │◄──────────────── FileAck {ok} ────────────│   (hash verified on disk)
   │          ... more files ...               │
   │── Complete ──────────────────────────────►│
   │                                          │   [files renamed from .part, history written]
```

**Pause/Resume/Cancel** are control frames either side can send at any time. **Resume** uses `TransferResponse.resume` (per-file byte offsets + completed flags); both sides re-hash the already-transferred prefix from disk so the final SHA-256 still covers the entire file. Interrupted incoming transfers persist their state to `<config>/incoming/<id>.json` so a sender can resume even after the receiver's connection died.

---

## Building from Source

Prerequisites: **Rust 1.77+** (MSVC toolchain), **Node.js 18+**, Windows 10/11 with VS Build Tools (C++ workload).

```powershell
git clone https://github.com/mrydev/LocalDrop.git LocalDrop
cd LocalDrop
npm install
npm run tauri dev      # development (hot reload)
npm run tauri build    # release build + NSIS installer
```

Artifacts land in `src-tauri/target/release/LocalDrop.exe`, with the installer under `src-tauri/target/release/bundle/nsis/`.

> Note: if your clone lives in a folder that carries the Windows read-only attribute (some Documents folders do), redirect Cargo's target directory by creating `src-tauri/.cargo/config.toml` with a `[build]` → `target-dir = "..."` entry pointing at a writable location such as `%LOCALAPPDATA%`.

## Testing

The test suite covers unit level (protocol framing, path sanitization, pairing crypto, identity, config, rate limiter) and full end-to-end node-to-node integration:

```powershell
cd src-tauri
cargo test -- --test-threads=4
```

**Actually executed in this repository** (real network over loopback, real TLS, real disk — no mocks):

| Test | What it proves |
|---|---|
| `util::tests` + `state::tests` (18 unit tests) | SHA-256 vectors, traversal rejection, filename sanitization, unique paths, protocol round-trip, frame codec, pairing math, cert stability, config round-trip, token bucket, stats view concurrency (deadlock regression) |
| `e2e::full_transfer_with_pairing` | First contact → PIN pairing → 3-file nested-folder transfer → byte-identical files, history + stats on both sides |
| `e2e::reject_from_unpaired_then_pair_and_retry` | Unpaired sender rejected with `pairing-required`; automatic pairing + retry; auto-accept path |
| `e2e::pause_and_resume` | Pause freezes progress; resume completes; content identical |
| `e2e::cancel_from_sender` | Cancel from sender; receiver cleans up partial files |
| `e2e::interrupted_transfer_resumes` | Connection killed mid-transfer; receiver keeps partial state; sender resumes from byte offsets; SHA-256 verified **across the resume boundary** |
| `e2e::receiver_rejects` | Rejection propagates to sender as `rejected` |
| `e2e::duplicate_filenames` | `dup.txt` → `dup (1).txt` → `dup (3).txt` |
| `e2e::path_traversal_is_blocked` | `../../evil`, `C:\abs`, `..\..` all rejected |

**Requires a second physical computer (cannot be tested on one machine):** real Wi-Fi/Ethernet discovery latency, firewall prompts, OS notification appearance, and multi-user flows. Everything else — including the full protocol — runs in the automated suite above.

## Architecture Overview

```
┌──────────────────────────── Rust backend (src-tauri/src) ────────────────────────────┐
│                                                                                      │
│  discovery.rs     UDP broadcast announce/listen + mDNS register/browse + manual      │
│                    device probes  ──► DeviceRegistry ──► Devices events to UI        │
│                                                                                      │
│  server.rs        TCP+TLS accept loop ──► receiver.rs (per-connection session)       │
│  handshake.rs     connect + Hello exchange (used by sender, probes, pairing)         │
│  sender.rs        outgoing sessions: pairing initiator, request, streaming engine,   │
│                   retry/backoff, resume                                              │
│  receiver.rs      incoming sessions: pairing responder, accept flow (UI prompt),     │
│                   file writer with .part files + meta persistence, hash verify       │
│  protocol.rs      frame codec + message types                                        │
│  secure.rs        rustls configs (fingerprint pinning instead of CA trust)           │
│  pairing.rs       X25519 + PIN derivation                                            │
│  identity.rs      persistent Ed25519 certificate = device identity                   │
│  transfer.rs      transfer manager, views, EMA speed tracker, token-bucket limiter   │
│  state.rs         AppState shared by everything (config, registry, history, stats)   │
│  commands.rs      Tauri IPC commands   tray.rs  tray icon   history.rs  persistence  │
│                                                                                      │
└──────────────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────── React frontend (src) ───────────────────────────────────┐
│  App.tsx (shell/theme/pages)   store/AppContext.tsx (state + event wiring)           │
│  pages: Dashboard · Devices · SendFiles · Incoming · History · Settings              │
│  i18n: English + Türkçe      components: TransferCard, PinDialog, Toasts, …          │
└──────────────────────────────────────────────────────────────────────────────────────┘
```

## Configuration Reference

Stored at `%APPDATA%\com.localdrop.app\config.json` (editable from Settings):

| Key | Default | Meaning |
|---|---|---|
| `deviceName` | computer name | Shown during discovery |
| `downloadDir` | `~\Downloads\LocalDrop` | Default receive directory |
| `lastDestination` | — | Last folder picked when accepting a transfer |
| `rememberLastDestination` | `true` | Picked folders become the default for the next transfer |
| `language` | `en` | `en` or `tr` |
| `theme` | `system` | `system`, `light`, `dark` |
| `autoAcceptTrusted` | `false` | Auto-accept transfers from paired devices |
| `speedLimitMbps` | `0` | Outgoing cap in MB/s; 0 = unlimited |
| `port` | `53310` | TCP+UDP port (restart required) |
| `startWithWindows` | `false` | Autostart via registry |
| `closeToTray` | `true` | Hide to tray on close |
| `notificationsEnabled` | `true` | Windows toasts |
| `debugLogs` | `false` | Verbose logging |
| `trustedDevices` | — | Paired devices (fingerprint, name, added date) |
| `manualDevices` | — | Manually added IP:port entries |

Logs: `%APPDATA%\com.localdrop.app\logs\localdrop.log` (rotates at 5 MB).

## FAQ

**Q: Does it work without internet?**
Yes. Everything is local: discovery (UDP/mDNS) and transfers (TCP/TLS) happen on your LAN.

**Q: How fast is it?**
On gigabit Ethernet expect 80–110 MB/s; on Wi-Fi the link speed is the limit. Enable *no* speed limit and both endpoints on wired connections for best results. SHA-256 and TLS have low CPU cost (ring, hardware acceleration where available).

**Q: What if the network drops mid-transfer?**
The sender retries automatically for up to 10 minutes with increasing backoff and resumes from the receiver's last verified byte. The receiver keeps `.localdrop-part` files until the transfer completes or is cancelled.

**Q: Can I run two instances on one machine?**
Yes, for testing: launch the second with `LocalDrop.exe --port=53311` (or set `LOCALDROP_PORT`). They will still discover each other via mDNS.

**Q: Where do interrupted-but-never-resumed files go?**
Partial files stay next to the destination as `*.localdrop-part` so you can inspect or delete them manually. Metadata older than an hour is converted into a `failed` history entry at startup.

## License

MIT © LocalDrop contributors.
