# Canvas-Bridge-PS · 交接说明

> 给接手本项目的 AI / 工程师：本文概括项目边界、已完成进度、运行/构建命令与下一步优化方向。

## 1. 项目定位与版权边界（务必遵守）
- **定位**：面向 Photoshop（含 Windows 便携版 PS 2026 / 27.1）的极简、独立 **AI 生图 ↔ PS 精准回贴** 伴侣工具。
- **架构**：**Rust + Tauri 2（WebView2 前端 + Win32 智能置顶吸附）** + **PS 极简无界面 UXP 桥接插件**（本机 `http://127.0.0.1:27182` 长轮询通信）。
- **功能边界**：只做「选区/整图捕获 + 多参考图 → 多官方/自定义 API 生图 → 对比预览 → 精准回贴 PS 新图层」；**不做**辉光/打光/滤镜/油画/校色等重型工具。
- **净室版权要求**：100% 独立原创代码，**严禁**从同级目录 `PS-Fix-Image` 中的 GPL-3.0 插件 `PixelRunner` 复制或改写代码、样式或资源。

## 2. 目录结构
- `src-tauri/src/`
  - `main.rs` / `lib.rs`：Tauri 2 入口、全部命令、异步任务调度、事件推送（`ps:status`、`task:updated`）。
  - `models.rs`：设置、渠道档案、捕获图像、任务历史等数据结构。
  - `storage.rs`：本地持久化（`%APPDATA%\CanvasBridgePS\settings.json` / `presets.json` / `history.json` / `images/*.png`）。
  - `bridge.rs`：本机 `127.0.0.1:27182` Axum HTTP 桥接服务（长轮询 `/bridge/poll`、命令回执 `/bridge/reply`、原始 RGB/RGBA 像素接收并无损编码 PNG `/bridge/upload-capture`、回贴图片分发 `/bridge/image/{id}`）。
  - `providers.rs`：多站点生图与模型发现引擎（`OpenAiCompat` + `Gemini` 协议适配器，支持非官方地址自动带 `?limit=100` 拉全量模型、过滤视频/音频/向量模型、图生图 multipart `/v1/images/edits` 与文生图 `/v1/images/generations` 且不混发冲突的 `size` + `aspect_ratio`）。
  - `win32_dock.rs`：Windows Win32 窗口联动（检测 `Photoshop.exe`/`PhotoshopPortable.exe`，支持 `SmartPsTop` 仅在 PS 前台置顶、`AlwaysOnTop`、`Normal`、一键贴边吸附 `snap_to_photoshop` 与焦点归还 `focus_photoshop`）。
- `src/`
  - `App.tsx`：三栏主界面（工作台 / 历史 / 渠道设置），支持工作台与设置页一键点选生图模型、`Ctrl+V` 贴参考图、`Ctrl+Enter` 快捷提交。
  - `components/ModelPicker.tsx`：可搜索全量模型弹窗（生图/全部切换 + 手动输入模型 ID）。
  - `components/CompareModal.tsx`：原图 ↔ AI 图拖动对比弹窗 + 贴合选区/铺满画布/居中回贴。
  - `api.ts` / `types.ts` / `styles.css`。
- `uxp-bridge/`
  - `manifest.json`（插件 ID `dev.canvasbridge.ps`，`host` 为对象，`manifestVersion: 5`）、`index.html`、`style.css`、`bridge.js`（基于 Adobe 公开 `imaging.getPixels` 与 `batchPlay` `placeEvent`/`transform`）。
  - `install-bridge.ps1`：安装到 C 盘及 D 盘便携版 External 目录，并以 **UTF-8 无 BOM** 更新 `PS.json`（Adobe C++ 解析器遇到 BOM 会报 Error code 3）。

## 3. 当前已验证状态（2026-12-25）
- [x] 本机已安装 Rust 工具链（`rustc 1.101.0` / `cargo 1.101.0`，位于 `%USERPROFILE%\.cargo\bin`）与 Node `v24.14.1`。
- [x] PS 极简桥接插件 `dev.canvasbridge.ps (0.1.0)` 已安装并实测**成功出现在 PS 增效工具菜单且与桌面端建立连接**。
- [x] 自定义 OpenAI 兼容中转实测拉取到全部 75 个模型；已在工作台和渠道设置加入一键点选模型标签 + 全量搜索弹窗，并排除 `i2v/t2v/r2v/v2v/happywan` 视频模型。
- [x] `cargo test`（3/3）、`tsc && vite build` 与 `npm run tauri build -- --no-bundle` 零错误零警告通过，Release 可执行文件位于 `src-tauri/target/release/canvas-bridge-ps.exe`。

## 4. 常用命令
```powershell
# 确保 Cargo 在 PATH 中
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

# 前端构建 & 类型检查
npm run build

# Rust 单元测试
cd src-tauri; cargo test

# 增量构建 Release 单文件 exe（先关闭正在运行的 canvas-bridge-ps.exe）
npm run tauri build -- --no-bundle

# 重新安装 PS 桥接插件（改了 uxp-bridge/ 时执行，之后重启 PS）
powershell -ExecutionPolicy Bypass -File .\uxp-bridge\install-bridge.ps1
```

## 5. 待后续 AI 继续推进的事项
1. **实测全链路闭环**：在真实 PS 文档中测试「选区捕获 → 自定义中转图生图/文生图 → 自动回贴对齐选区」，如特定中转站对 `/v1/images/edits` multipart 字段或 `size` 参数有差异（例如需要 JSON `image` base64 或 `aspect_ratio`），在 `src-tauri/src/providers.rs` 做精准兼容。
2. **智能置顶与折叠手感打磨**：实测 Win32 `SmartPsTop` 切换焦点与贴边吸附体验，可增加「一键折叠成边缘小条 / 全局热键呼出」。
3. **扩展更多官方生图站点**：按 `ProviderProtocol` 插件化扩展更多官方生图 API（如通义万相、豆包即梦、BFL Flux 等），保持界面极简不臃肿。
4. **注意安全**：本机 API Key 仅存在 `%APPDATA%\CanvasBridgePS\settings.json`，切勿写入仓库或日志。
