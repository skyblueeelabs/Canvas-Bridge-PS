# Contributing to Canvas Bridge PS

Thank you for helping make **Canvas Bridge PS** better! This project is 100% local, open-source under **GNU AGPL-3.0**, and welcomes contributions of all sizes—from ComfyUI workflow JSONs and provider compatibility reports to Rust/React pull requests.

## Ways to Contribute (Ranked Easiest to Deepest)

1. **Share a ComfyUI Workflow Template (No Coding Needed)**
   - Drop your tested `Export (API)` `.api.json` workflow into [`workflows/`](./workflows/README.md) and open a PR.
2. **Submit Provider Compatibility Reports**
   - Tested one of the built-in presets (OpenAI, Gemini, DashScope, Ark, BigModel, SiliconFlow, Hunyuan, SD WebUI, ComfyUI)? Open an issue using the **Provider Compatibility Report** template with logs from the in-app **Logs** tab.
3. **Add or Improve a Provider Protocol**
   - Backend providers live in clean, modular files under [`src-tauri/src/providers/`](./src-tauri/src/providers/):
     - `mod.rs` — shared HTTP/PNG helpers & protocol dispatch
     - `openai.rs` — OpenAI-compatible & Gemini/Banana passthrough
     - `gemini.rs` — Gemini native protocol
     - `runninghub.rs` — RunningHub OpenAPI v2 & AI App
     - `sd_webui.rs` — Local SD WebUI / Forge (`--api`)
     - `comfyui.rs` — Zero-custom-node ComfyUI HTTP + WebSocket workflow engine
     - `balance.rs` — Multi-provider balance & local GPU/VRAM probes
     - `polish.rs` — Prompt polishing & lock-shape constraint
   - Every new protocol or bug fix should include a Mock Axum E2E or unit test in `src-tauri/src/providers/tests.rs`.
4. **Photoshop UXP Bridge Improvements**
   - The embedded UXP plugin lives in [`uxp-bridge/`](./uxp-bridge/). Always target official Adobe Photoshop UXP public APIs (`photoshop` / `uxp`) and preserve 0px closed-loop placement accuracy.

## Local Development Setup

### Prerequisites
- Windows 10/11 x64 + Adobe Photoshop 2025 (26.0+) with UXP runtime
- Node.js 20+ & npm
- Rust stable toolchain (MSVC) + Tauri 2 prerequisites (WebView2)

### Run & Verify
```powershell
npm install
npm run tauri dev                                 # Start Vite + Tauri dev window

# Before opening a PR, please verify both frontend & backend:
npm run build                                     # TypeScript type-check + Vite bundle
cargo test --manifest-path src-tauri/Cargo.toml   # Full Rust unit & Mock E2E test suite
```

## Guidelines & Boundaries

- **Stay Local & Pure**: Do not introduce telemetry, mandatory login, cloud relay lock-in, or closed-source binaries.
- **No Secrets in Commits**: Never commit API keys, signing keys, or personal config dumps.
- **License Compliance**: All contributions are licensed under **GNU AGPL-3.0** (see [LICENSE](./LICENSE)).
