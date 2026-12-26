# Third-party notices

Local Model Launcher is licensed under the MIT License with a No-Anthropic / No-Claude restriction (see `LICENSE`). The notices below cover third-party engine helpers, libraries, icons, and packaging tools used by this project.

## llama.cpp — GGUF helper

- Project: https://github.com/ggml-org/llama.cpp
- License: MIT
- Usage: `llama-server.exe` is launched as a helper process and serves local GGUF
  models through its OpenAI-compatible API. Binaries are not committed to this
  repository; `scripts/bootstrap-llama.ps1` downloads the upstream Windows
  release binaries (CUDA, Vulkan, or CPU) into `Vendor/llama/`.

## Rust crates & UI framework

Local Model Launcher is statically linked against the following direct Rust
dependencies (see `Cargo.toml` and `Cargo.lock` for exact versions and
transitive dependencies):

- **GPUI** (`gpui`, https://github.com/zed-industries/zed) — Apache-2.0
- **serde / serde_json** (https://github.com/serde-rs/serde) — MIT OR Apache-2.0
- **regex** (https://github.com/rust-lang/regex) — MIT OR Apache-2.0
- **rfd** (https://github.com/PolyMeilex/rfd) — MIT
- **dirs** (https://github.com/dirs-dev/dirs-rs) — MIT OR Apache-2.0
- **image** (https://github.com/image-rs/image) — MIT OR Apache-2.0
- **ureq** (https://github.com/algesten/ureq) — MIT OR Apache-2.0
- **windows-sys** (https://github.com/microsoft/windows-rs) — MIT OR Apache-2.0

## Icons

- Inline SVG UI icons are based on [Lucide](https://lucide.dev) (ISC License).

## Windows system libraries & packaging

- Local Model Launcher links against standard Windows system DLLs (including
  Direct3D 11, DirectComposition, DWM, Shell32, and `d3dcompiler_47.dll`)
  provided by the operating system.
- The Windows setup executable is compiled with
  [Inno Setup 6](https://jrsoftware.org/isinfo.php) (Inno Setup License), which
  is a packaging tool and not part of the application runtime.
