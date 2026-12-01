# Installing LocalDrop

## Option A — Installer (recommended)

1. **Download** `LocalDrop_1.0.0_x64-setup.exe` from the [Releases](https://github.com/mrydev/LocalDrop/releases) page.
2. **Double-click** the installer. Windows SmartScreen may show "Windows protected your PC" because the app is not store-signed — click **More info → Run anyway**.
3. Follow the setup wizard. It installs:
   - `LocalDrop.exe` plus support files into `%LOCALAPPDATA%\LocalDrop\`
   - Start-menu shortcuts (current user only — no admin rights needed)
4. **Launch LocalDrop** from the Start menu.
5. **Windows Firewall**: on first launch Windows asks to allow LocalDrop on private networks — tick **Private networks** and confirm. (The installer already requests this rule; the prompt is a safety net.)

Repeat on every computer that should share files.

## Option B — Portable executable

No installation at all:

1. Copy `LocalDrop.exe` from the [Releases](https://github.com/mrydev/LocalDrop/releases) page to any folder.
2. Double-click to run.
3. Allow it through the firewall when prompted.

The portable build stores its settings in `%APPDATA%\com.localdrop.app\` like the installed one. Autostart and shortcuts are not configured automatically in this mode (you can still enable *Start with Windows* from Settings, which works identically).

## Verifying it works

1. Start LocalDrop on two computers in the same network.
2. Within ~5 seconds each should list the other under **Devices** with a green status dot.
3. Follow the pairing flow (see README → *Quick Start*).

## Uninstalling

- Installed version: Windows Settings → Apps → LocalDrop → Uninstall. Settings and logs remain in `%APPDATA%\com.localdrop.app\` and can be deleted manually.
- Portable version: delete the executable and optionally `%APPDATA%\com.localdrop.app\`.

## Silent install (for admins)

```powershell
.\LocalDrop_1.0.0_x64-setup.exe /S            # silent install (per-user)
.\LocalDrop_1.0.0_x64-setup.exe /S /D=C:\Apps # silent install to custom dir
```

The NSIS installer supports standard flags (`/S`, `/D=`).

## Firewall rule via PowerShell (manual)

If the firewall prompt was dismissed:

```powershell
New-NetFirewallRule -DisplayName "LocalDrop" -Direction Inbound `
  -Program "C:\Users\<you>\AppData\Local\LocalDrop\LocalDrop.exe" `
  -Action Allow -Profile Private
```

See [NETWORK-TROUBLESHOOTING.md](NETWORK-TROUBLESHOOTING.md) if devices don't find each other.
