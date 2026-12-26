# Local Model Launcher

A lightweight, native Windows system-tray application built in **Rust + GPUI** for launching local **GGUF** language models via `llama-server.exe` and exposing them as an OpenAI-compatible local endpoint for coding agents such as [OpenCode](https://opencode.ai).

No chat interface, no model downloader, no telemetry — pick a model folder, click play, and connect your tools.

<p align="center">
  <img src="docs/screenshot.png" alt="Local Model Launcher" width="448" />
</p>

## Features

- **Native Single-Binary App (Rust + GPUI):** Renders via Direct3D 11 DirectComposition without triggering GPU capture overlays, with zero .NET, Electron, or Node.js runtime overhead.
- **System-Tray Workflow:**
  - **Left-click** toggles the frameless bottom-right popover (also dismissible with `Esc`).
  - **Right-click** opens the native tray menu (*Show / Hide*, *Start / Stop Model*, *Settings…*, *Quit*).
- **GGUF Library Scanner:**
  - Discovers single `.gguf` files as well as multi-part split archives (`…-00001-of-0000N.gguf`).
  - Reads `general.*` metadata directly from GGUF headers to display clean, human-readable model names and quantization badges.
  - Automatically skips incomplete splits and `mmproj` projector files.
- **Inline Compact Settings:**
  - **Port:** Configurable localhost port (default `12345`).
  - **Context Size:** `16K`, `32K`, `64K`, `128K`, or `256K` tokens.
  - **Compute / Offload:**
    - **Auto (GPU + RAM)** — fits as many layers as possible into VRAM and offloads the remainder to system RAM.
    - **Full GPU (VRAM)** — keeps all layers in VRAM for maximum throughput.
    - **CPU / RAM Only** — runs strictly on CPU and system RAM.
  - **Folders & Engine:** Manage multiple model folders and select a custom `llama-server.exe` if desired.
- **OpenCode Integration:**
  - Exposes a stable local endpoint (`http://127.0.0.1:<port>/v1`) with model ID `localstarter/local`.
  - One-click **Copy OpenCode Configuration** or temporary **Write to OpenCode Config** (with automatic `.bak` backup and clean restore on stop or exit).
- **Safe Process Lifecycle:**
  - Runs `llama-server.exe` without a visible console window (`CREATE_NO_WINDOW`).
  - Uses a Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) and PID tracking so the inference server is always terminated cleanly when the app exits.

## Quick Start

### 1. Download `llama-server.exe`

Run the bootstrap script for your hardware backend:

```powershell
# NVIDIA GPU (auto-detects CUDA version via nvidia-smi)
powershell -ExecutionPolicy Bypass -File .\scripts\bootstrap-llama.ps1 -Backend cuda

# Universal GPU (NVIDIA / AMD / Intel via Vulkan)
powershell -ExecutionPolicy Bypass -File .\scripts\bootstrap-llama.ps1 -Backend vulkan

# CPU / System RAM only
powershell -ExecutionPolicy Bypass -File .\scripts\bootstrap-llama.ps1 -Backend cpu
```

The binaries are placed in `Vendor\llama\` and detected automatically.

### 2. Build Release Binary

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\build-release.ps1
```

Outputs `dist\LocalModelLauncher.exe`.

### 3. Build Windows Installer

Requires [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`):

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\build-installer.ps1
```

Outputs `dist\LocalModelLauncher-Setup-1.0.0.exe`. Pass `-BundleLlama` to bundle `dist\helpers\llama\*` inside the installer.

### 4. Development & Tests

```powershell
cargo test
cargo run
```

## Using with OpenCode

1. Click the tray icon, open the model selector, and choose **Add Model Folder…**.
2. Select a model and press **Play**. Wait until status reads **Running · http://127.0.0.1:12345/v1**.
3. Open the **OpenCode** panel in the popover and either:
   - click **Write to OpenCode Config** while the model is running, or
   - click **Copy OpenCode Configuration** and paste it into `%USERPROFILE%\.config\opencode\opencode.jsonc`.
4. Restart OpenCode and select `localstarter/local`.

## Limitations

- Text models only (no vision projectors or embeddings)
- One running model at a time
- Loopback-only (`127.0.0.1`) — no LAN access, chat UI, model downloader, or auto-updater

## Data Paths

- **Settings:** `%APPDATA%\LocalStarter\settings.json`
- **Engine Log:** `%APPDATA%\LocalStarter\engine.log`
- **PID Record:** `%APPDATA%\LocalStarter\engine.json`
- **OpenCode Undo State:** `%APPDATA%\LocalStarter\opencode-integration.json`
- **OpenCode Config:** `%USERPROFILE%\.config\opencode\opencode.json(c)`

## License & Third-Party Notices

Licensed under the MIT License with a **No-Anthropic / No-Claude restriction** — see [LICENSE](LICENSE). Because of that additional restriction, it is not an OSI-approved open-source license.

Third-party helper, library, and tool notices are documented in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
