# SillyTavern Launcher GUI

A native Windows 11 Fluent desktop launcher for [SillyTavern](https://github.com/SillyTavern/SillyTavern), built with **Tauri v2 (Rust)** and **React 19 / TypeScript / Tailwind CSS v4**.

## Features

- **Zero Console Popups & Clean Process Lifecycle**: Launches SillyTavern, Git, npm, Cloudflare Tunnel, and Antigravity Bridge headlessly via `CREATE_NO_WINDOW` and attaches long-running processes to a Windows `JobObject` (`KILL_ON_JOB_CLOSE`) to prevent orphaned background processes.
- **Guided First-Time Setup**: Automatically checks prerequisites and can install isolated portable **Node.js** and **Git** runtimes alongside cloning and configuring SillyTavern.
- **Portable & Standard Modes**: Runs in portable mode automatically when placed beside `SillyTavern/` or `launcher-settings.json`, or stores settings in `%APPDATA%\SillyTavern-Launcher-GUI\`.
- **System Tray Integration**: Optionally minimizes to the Windows system tray while SillyTavern, Tunnel, or Bridge services remain active.
- **Live ANSI Console**: Streams full stdout/stderr logs with ANSI color rendering, source filters, and quick copy/clear actions.
- **Updates & Git Branch Management**: Checks SillyTavern updates, lists/switches branches (`release`, `staging`, etc.), resolves git conflicts, runs safe `npm install` repairs, and checks launcher GitHub Releases.
- **Visual & Raw `config.yaml` Editor + SSL**: Edits SillyTavern settings while preserving unknown YAML keys and writing `config.yaml.bak` backups; includes one-click self-signed SSL certificate generation.
- **Remote Access**: Built-in Cloudflare Quick Tunnel (`cloudflared`) support and Tailscale status integration.
- **Per-Account ZIP Backups**: Creates, restores (Zip Slip protected), and manages account data backups.
- **Diagnostics & Port Inspector**: Inspects port conflicts (`EADDRINUSE`), terminates blocking processes, reinstalls `node_modules`, and clears npm cache.
- **Embedded Antigravity Bridge**: Local loopback OpenAI-compatible HTTP server (`http://127.0.0.1:8045/v1`) powered exclusively by the official first-party `agy` CLI (`agy acp` hybrid + `agy -p` fallback) with an isolated tool-free RP agent workspace, SSE cancellation, reasoning/effort support, and one-click SillyTavern Connection Manager profile setup.

## Quick Start (Windows x64)

1. Download `SillyTavern-Launcher-v0.1.0-windows-x64-portable.exe` from the [Releases](https://github.com/DomDotDot/SillyTavern-Launcher-GUI/releases) page.
2. *(Optional)* Verify its checksum against `SHA256SUMS.txt`:
   ```powershell
   Get-FileHash .\SillyTavern-Launcher-v0.1.0-windows-x64-portable.exe -Algorithm SHA256
   ```
3. Run the executable directly:
   - **Portable mode**: Place the `.exe` in the parent folder next to your existing `SillyTavern/` folder (or next to a `launcher-settings.json` file).
   - **Standard mode**: Run it from any folder and follow the Guided Setup wizard or select an existing SillyTavern installation.

> **Note on Windows SmartScreen**: Release builds are currently unsigned, so Windows Defender SmartScreen may display an "Unknown publisher" warning on first launch. Click **More info → Run anyway** after verifying the SHA-256 checksum.

## Antigravity Bridge Setup

1. Open the **Bridge** tab inside SillyTavern Launcher.
2. Install the official first-party `agy` CLI (via the **Install Antigravity CLI** button or `irm https://antigravity.google/cli/install.ps1 | iex`).
3. Click **Sign in (`agy login`)** to authenticate through the official CLI flow.
4. Start the Bridge (`http://127.0.0.1:8045/v1`).
5. Connect SillyTavern automatically using **Add SillyTavern Connection Profile** (while SillyTavern is stopped) or manually via **Chat Completion → Custom (OpenAI-compatible)** pointing to `http://127.0.0.1:8045/v1`.

## Building from Source

### Prerequisites (Windows)

- [Node.js](https://nodejs.org/) (v20+) & [pnpm](https://pnpm.io/)
- [Rust](https://www.rust-lang.org/) (MSVC toolchain)
- Microsoft Edge WebView2 Runtime (preinstalled on Windows 11)

### Commands (PowerShell)

```powershell
# Install frontend dependencies
pnpm install

# Run typecheck, frontend build, Rust lints, and unit tests
pnpm exec tsc --noEmit
pnpm build
cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri\Cargo.toml

# Run in development mode
pnpm tauri dev

# Build standalone portable .exe
pnpm tauri build --no-bundle
```

The compiled executable is output to `src-tauri\target\release\sillytavern-launcher-gui.exe`.

## License

Licensed under the [MIT License](LICENSE).
