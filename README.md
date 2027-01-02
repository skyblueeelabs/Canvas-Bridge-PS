<div align="center">

<img src="./docs/images/icon.png" alt="Canvas Bridge PS" width="84" height="84" />

# Canvas Bridge PS

**Zero-Custom-Node ComfyUI · Multi-Provider Cloud APIs · 0px Closed-Loop Photoshop Placement**
**100% Local & Open-Source (GNU AGPL-3.0) — No API Reselling, No Middleman Server, No Lock-In**
*(Windows x64 · Adobe Photoshop 2025 / 26.0+ · Rust + Tauri 2 + UXP Local Bridge)*

**English** | [简体中文](./README_CN.md)

[![License: AGPL v3](https://img.shields.io/badge/License-AGPL--3.0-f59e0b?style=for-the-badge)](./LICENSE)
[![GitHub Releases](https://img.shields.io/github/v/release/skyblueeelabs/Canvas-Bridge-PS?style=for-the-badge&color=06b6d4&label=Releases)](https://github.com/skyblueeelabs/Canvas-Bridge-PS/releases/latest)
[![Website](https://img.shields.io/badge/Website-GitHub%20Pages-6366f1?style=for-the-badge)](https://skyblueeelabs.github.io/Canvas-Bridge-PS/)
[![CN Mirror](https://img.shields.io/badge/CN%20Download-Gitee%20Releases-c71d23?style=for-the-badge)](https://gitee.com/skyblueee_1024/Canvas-Bridge-PS-Releases/releases)

</div>

---

## Philosophy: Precision "Hands & Feet" for Photoshop — You Own the "Brain"

Most AI plugins for Photoshop either lock you behind a paid credit middleman, require closed-source UXP binaries, or force you to install fragile Python custom nodes inside ComfyUI.

**Canvas Bridge PS** takes a different approach:

- **Pure Local "Hands & Feet"**: Millisecond selection capture via Photoshop UXP WebSocket, **0px closed-loop placement** directly above your active layer (immune to 300 DPI transform offset bugs), Win32 `SetWinEventHook` 60–144Hz companion window docking, 144Hz GPU split/blink comparison (`Hold Space`), local DPAPI key encryption, and automated history archiving.
- **Bring Your Own "Brain" (Local or Cloud)**:
  - **Local ComfyUI (Zero Custom Nodes)**: Point to `http://127.0.0.1:8188`, import any **Workflow → Export (API)** `.json` or even a **ComfyUI-generated `.png`** (auto-extracts embedded `prompt` metadata). Auto-detects positive/negative prompts, `LoadImage`, seed, steps, CFG, denoise, and output nodes—with live WebSocket step progress (`KSampler 14/20`), GPU VRAM monitoring, and true `/interrupt` cancellation.
  - **Local SD WebUI / Forge (`--api`)**: Direct local connection with multi-LoRA sliders, samplers, schedulers, VAE, and Hires.fix.
  - **19 Built-in Provider Presets**: Custom endpoint, ComfyUI, SD WebUI / Forge, OpenAI-compatible relays (NewAPI / OneAPI / Tokeness), Gemini native, RunningHub OpenAPI v2, DeepSeek, Xiaomi MiMo, Aliyun DashScope, Volcengine Ark, Zhipu BigModel, SiliconFlow, Tencent Hunyuan, Moonshot Kimi, MiniMax, LongCat, Ant Digital, and more.

> [!NOTE]
> **Transparent Compatibility Status**: Windows x64 + Photoshop 2025 (26.0+), local ComfyUI (FLUX.2 Klein 4B / SDXL workflows), OpenAI-compatible relays, RunningHub, DeepSeek, and Xiaomi MiMo are live-verified. Other built-in presets and SD WebUI / Forge are implemented per official specs—see [workflows/README.md](./workflows/README.md) and welcome to open an [Issue](./.github/ISSUE_TEMPLATE/provider_compatibility.yml) with logs from the in-app **Logs** tab!

---

## Screenshots

<p align="center">
  <img src="./docs/images/real-workbench.png" alt="Canvas Bridge PS Widescreen Workbench" width="100%" />
</p>

| Companion Mode (Docks Beside PS) | History & Favorite Groups | Supplier Workbench (19 Presets) |
| :---: | :---: | :---: |
| <img src="./docs/images/real-companion.png" alt="Companion Mode" width="100%" /> | <img src="./docs/images/real-history.png" alt="History Gallery" width="100%" /> | <img src="./docs/images/real-suppliers.png" alt="Suppliers Workbench" width="100%" /> |

<p align="center">
  <img src="./docs/images/showcase-precision.jpg" alt="0px Precision Inpaint Placement" width="88%" />
</p>

---

## Key Features

- **Zero-Custom-Node ComfyUI Engine**
  - **No Python plugins required in ComfyUI**: Works out-of-the-box with stock ComfyUI (`127.0.0.1:8188`) or remote LAN/cloud ComfyUI servers.
  - **Import `.json` or `.png`**: Supports `Workflow → Export (API)` JSON as well as ComfyUI-generated PNG files containing embedded prompt metadata.
  - **Smart Graph Auto-Detection + Manual Override**: Traces upstream sampler conditioning links (supports `FluxGuidance`, SDXL, ControlNet, Qwen-Image-Edit) to auto-map positive/negative prompts, `LoadImage`, reference image, seed, steps, CFG, denoise, canvas size, and output nodes—every binding can be customized via dropdowns.
  - **Live WS Progress & Real Cancel**: Streams active node name and step progress (`KSampler 12/20 (60%)`) in real time; cancelling calls `/queue` delete + `/interrupt` to immediately free your GPU.
  - Starter templates included in [`workflows/`](./workflows/README.md).
- **0px Closed-Loop Photoshop UXP Placement**
  - Decouples scaling from pixel translation with up to 4 self-calibrating feedback iterations to eliminate non-72 DPI (e.g. 300 DPI) offset drift.
  - Preserves active selections via temporary alpha channels and automatically places generated results **directly above the currently selected layer** (including inside nested layer groups).
  - Supports **Replace Last Placed Layer**, `Alt+1~4` quick placement, and **Lock Shape & Edges** constraint toggle.
- **144Hz Visual Review & Zero-Friction Workflow**
  - Custom `cbimg://` zero-copy protocol + Fast+Sub PNG capture encoding (~5ms) + disk thumbnail cache.
  - 144Hz GPU split slider, 100%–500% pan/zoom inspection, `Hold Space` blink compare against original, multi-model parallel slots (1 / 2 / 4 images), and permanent favorite groups.
- **Built-in Multi-Version Photoshop Launcher & Win32 Docking**
  - Auto-detects registry, standard, and portable Photoshop installs; launches cleanly via Windows `explorer.exe` (`IShellDispatch2`) outside the companion process tree.
  - One-click embedded UXP plugin install/update and millisecond disconnect detection via WebSocket.
- **Security & Portable Migration**
  - API keys encrypted locally via Windows **DPAPI**; portable JSON export/import for migrating across machines.

---

## Quick Start

### End Users (Windows x64)
1. Download the latest `Canvas-Bridge-PS_<version>_x64-setup.exe` from [GitHub Releases](https://github.com/skyblueeelabs/Canvas-Bridge-PS/releases/latest) (or [Gitee Mirror](https://gitee.com/skyblueee_1024/Canvas-Bridge-PS-Releases/releases) in China).
2. Launch the app and click **One-Click Install Bridge Plugin** at the top banner.
3. Restart Photoshop and open **Plugins → Canvas Bridge**.
4. In **Suppliers**:
   - **For ComfyUI**: Choose **ComfyUI** (`http://127.0.0.1:8188`), click **Workflow Manager**, import any ComfyUI `Export (API)` `.json` or generated `.png`, and start painting!
   - **For Cloud APIs**: Pick a preset, paste your API key, click **Test & Fetch Models**, and save.

### Build from Source

```powershell
npm install
npm run tauri dev                                 # Development mode (Vite + Tauri)
npm run build                                     # TypeScript check + production bundle
cargo test --manifest-path src-tauri/Cargo.toml   # Full Rust unit & Mock E2E test suite
npm run tauri build -- --bundles nsis             # Build Windows NSIS installer
```

---

## Contributing

Contributions are warmly welcomed—even without writing Rust or React!
- **Share a ComfyUI Workflow**: Add your tested `.api.json` workflow to [`workflows/`](./workflows/README.md) via PR.
- **Report Provider Compatibility**: Help us verify more providers using the [Provider Compatibility template](./.github/ISSUE_TEMPLATE/provider_compatibility.yml).
- **Code Contributions**: Check [`CONTRIBUTING.md`](./CONTRIBUTING.md) for the modular backend layout (`src-tauri/src/providers/`) and local test commands.

## License

Licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)** — see [LICENSE](./LICENSE).
Free for personal use, learning, and open-source collaboration. Any modified redistribution, repackaging, or hosted service built on this project must disclose complete source code under AGPL-3.0.
