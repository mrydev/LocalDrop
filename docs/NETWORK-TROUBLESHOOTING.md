# LocalDrop Network Troubleshooting Guide

LocalDrop needs three things to work: **both devices on the same local network**, **discovery traffic allowed** (UDP 53310 broadcast + mDNS on UDP 5353), and **transfer traffic allowed** (TCP 53310). This guide walks through diagnosing every common failure, from "no devices show up" to "transfers are slow".

---

## 1. No devices appear in the Devices list

### Step 1 — Check both apps are running and healthy
Open **Dashboard** on both machines. The network pill in the top-right must say *Healthy*. If it says *Not listening*:

- Another program uses port 53310 (an earlier LocalDrop instance, or another app). Close it, or change the port in **Settings → Network** (restart required).
- Run in a terminal to check what holds the port:
  ```powershell
  netstat -ano | findstr :53310
  ```

### Step 2 — Check they're really on the same network
On each machine:
```powershell
ipconfig
```
Compare the IPv4 address of the active adapter. They must be in the **same subnet** (e.g. `192.168.1.x` on both). Typical problems:

- One machine is on the **guest Wi-Fi**, the other on the **main Wi-Fi** — guest networks isolate clients. Connect both to the same SSID.
- One machine is on **Wi-Fi**, the other on a **powerline/ethernet segment behind a different router** — the networks are separate L3 segments. Broadcasts don't cross routers.
- **VPN active** — a VPN often blocks local traffic. Disable it on both sides and try again.
- **Hotspot/tethering** — some phone hotspots isolate clients from each other.

### Step 3 — Check the Windows Firewall
Windows Firewall must allow LocalDrop on **Private** networks (the app binds 0.0.0.0:53310 TCP+UDP).

```powershell
# Check for an existing rule
Get-NetFirewallRule -DisplayName "*LocalDrop*" | Format-List DisplayName, Enabled, Direction, Profile

# Create the rule if missing (adjust the path for portable installs)
New-NetFirewallRule -DisplayName "LocalDrop" -Direction Inbound `
  -Program "$env:LOCALAPPDATA\LocalDrop\LocalDrop.exe" `
  -Action Allow -Profile Private
```

Also make sure the current network is marked **Private**:
```powershell
Get-NetConnectionProfile
# If it says Public:
Set-NetConnectionProfile -InterfaceAlias "Wi-Fi" -NetworkCategory Private
```

### Step 4 — Check that UDP broadcast and multicast survive
Some access points filter broadcast/multicast ("client isolation", "AP isolation", "wireless isolation"). If Steps 1–3 pass but devices still don't appear:

1. Open **Devices → Add device by IP** on machine A.
2. Enter machine B's IPv4 address (from `ipconfig`).
3. Click **Add**.

If B appears and pairing works, your network is fine — only discovery broadcasts are blocked. You can keep using manual IPs (they're remembered), or fix the router:

- Look for settings named *AP isolation*, *Client isolation*, *Wireless isolation*, *P2P blocking* in your router's Wi-Fi options and disable them.
- On corporate/managed networks, ask IT whether mDNS (UDP 5353 multicast) is permitted; some enterprise Wi-Fi systems suppress it.

### Step 5 — Use the built-in diagnostics
**Settings → Network** shows every interface with IP/netmask — verify both machines list an address in the same subnet. **Devices → Ping** (activity icon) measures round-trip time to a device over a real TLS handshake.

---

## 2. Device shows as offline

- The app on the other machine was closed or the computer went to sleep. Devices are marked offline after ~12 s without announcements and removed from the list after 10 min.
- The other machine changed Wi-Fi networks; it will reappear on the new one automatically.
- **Tray mode**: closing the window keeps LocalDrop running in the tray — check the system tray icon.

---

## 3. Pairing problems

### "Pairing timed out"
- You have 2 minutes to type the PIN. Start again with **Devices → Pair**.
- The PIN is shown on the **initiating** device (the one where you clicked Pair). Type it on the **other** device.

### "Incorrect PIN"
- The PIN is derived from a key exchange between exactly these two devices. A typo is the usual cause — retype carefully.
- If it repeatedly fails on a network you don't control, an active middlebox could be interfering with connections; try a different network.

### Transfers are rejected with "pairing-required"
- The target device removed your trust (or was reinstalled). Pair again from the **Devices** page.

---

## 4. Transfer problems

### Transfer stuck at "Connecting"
- The peer went offline between discovery and the send. It will retry for 10 minutes; the status flips to *Reconnecting* with backoff.

### Transfer interrupted
- If the network blips, the sender retries automatically and **resumes from the last verified byte** — watch the progress bar continue where it stopped.
- If the sender gives up (after 10 minutes), the transfer is marked *failed*. Partial files remain on the receiver as `*.localdrop-part`.

### "SHA-256 mismatch"
- Extremely rare; means bits changed in transit (failing RAM/disk/NIC or genuine interference). LocalDrop retransmits the file automatically up to twice before failing the transfer.

### Speed is much lower than expected
1. **Wi-Fi**: check the link rate — `netsh wlan show interfaces` → *Receive rate (Mbps)*. Real throughput is typically 40–60% of that.
2. **Speed limit enabled?** Settings → Transfers → Speed limit must be `0` for unlimited.
3. One slow endpoint: open Task Manager → Performance on both — LocalDrop should show low CPU; if one machine is maxed, that machine is the bottleneck.
4. Expected ballparks: gigabit Ethernet ≈ 80–110 MB/s; Wi-Fi 5 (ac) ≈ 20–60 MB/s; Wi-Fi 6 (ax) ≈ 50–120 MB/s.

### Sending to yourself on one machine (testing)
Launch a second instance with a different port:
```powershell
LocalDrop.exe --port=53311
```
Both instances discover each other via mDNS and can pair/transfer normally.

---

## 5. Logs and diagnostics data

- **Log file**: `%APPDATA%\com.localdrop.app\logs\localdrop.log` (opens from **Settings → Diagnostics → Open log folder**). Enable *Verbose logging* in Settings for debug detail, then restart.
- **History**: the History page records every finished/failed transfer with errors.
- **Config**: `%APPDATA%\com.localdrop.app\config.json`.

### Collecting a report for an issue
```powershell
Get-Content "$env:APPDATA\com.localdrop.app\logs\localdrop.log" -Tail 200
ipconfig /all
Get-NetFirewallRule -DisplayName "*LocalDrop*" | Format-List
```

---

## 6. Ports reference

| Port | Protocol | Used for |
|---|---|---|
| 53310/udp | UDP broadcast | Discovery announcements |
| 5353/udp | mDNS multicast | Alternative discovery (`_localdrop._tcp.local.`) |
| 53310/tcp | TCP + TLS 1.3 | All file transfers and pairing |

Changing the port (Settings → Network) changes the TCP+UDP port together; mDNS stays on 5353. After a port change, restart the app on **both** machines.
