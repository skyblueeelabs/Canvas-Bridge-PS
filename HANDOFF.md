# Canvas-Bridge-PS · 交接说明

> 给接手本项目的 AI / 工程师：本文概括项目边界、当前架构状态、运行/构建与发版命令，以及后续推进方向。

## 1. 项目定位与合规边界（务必遵守）

- **定位**：纯本地开源（**GNU AGPL-3.0**）的 Windows Photoshop（2025 / 26.0+，含保留 UXP 的便携版）AI 桥接伴侣工具——只做精准的「手脚」（选区捕获、0px 闭环回贴、帧级跟随、144Hz 对比与归档），不提供/不售卖 API、不设官方中转服务器。
- **架构**：**Rust + Tauri 2（WebView2 React 19 前端 + Win32 `SetWinEventHook` 帧级跟随 + `cbimg` 零拷贝媒体协议）** + **Photoshop UXP 桥接插件**（本机 `127.0.0.1:27182` WebSocket 全双工推送 + HTTP 兜底）。
- **功能边界**：聚焦「选区/整图捕获 + 多参考图 → 多供应商/多模型生图或本地 SD → 144Hz 对比预览 → 0px 精准回贴到当前选中图层正上方」；不做滤镜/调色/重型编辑器。
- **开源与版权红线**：100% 独立原创代码与宽松/兼容开源依赖，禁止引入闭源商业代码或将临时原型工具导出脚本提交至仓库。

## 2. 目录结构

### 后端 `src-tauri/src/`
- `lib.rs`：Tauri 2 入口、全部 IPC 命令、`cbimg` 自定义零拷贝媒体协议（含 `.cache/thumbs` 磁盘缩略图缓存）、任务调度与事件推送（`ps:status`、`task:updated`、`app:log`）。
- `models.rs`：AppSettings、供应商档案、GenerationSlot、本地 SD 参数/LoRA、任务历史、收藏分组、提示词历史等数据结构。
- `storage.rs`：软件数据目录（`AppData`）与图片保存目录（`Images`）管理、DPAPI 加密持久化、原子写盘、过期备份自动清理（保护收藏）与旧版 C 盘历史数据迁移。
- `bridge.rs`：本机 Axum 桥接服务（WebSocket 实时推送 + HTTP 兼容兜底、UXP Origin 放行、首包即时确认、WS/HTTP 心跳解耦毫秒级断连感知、高速 PNG 捕获编码）。
- `ps_launcher.rs`：多版本 Photoshop 自动探测（注册表/磁盘/运行中/深层便携外层合并）、自定义启动文件（`.exe/.lnk/.bat/.cmd`）与桌面 `explorer.exe`（`IShellDispatch2`）委托启动。
- `providers/`：模块化协议目录（`mod.rs`、`openai.rs`、`gemini.rs`、`runninghub.rs`、`sd_webui.rs`、`comfyui.rs`、`balance.rs`、`polish.rs`、`tests.rs`），覆盖 OpenAI 兼容、Gemini 原生、RunningHub OpenAPI v2、本地 SD WebUI / Forge 与零侵入 ComfyUI HTTP+WS 工作流引擎。
- `net_proxy.rs`：实时读取 Windows 注册表系统代理，支持跟随系统代理 / 直连 / 自定义代理热切换与通道检测。
- `updater.rs`：双源自动更新校验（Gitee 国内镜像 `update/latest-cn.json` 优先 → GitHub 兜底，minisign 签名校验）。
- `logger.rs`：无锁异步缓冲日志线程，按天落盘 `<AppData>\logs\app-YYYY-MM-DD.log` 并推送前端。
- `plugin_install.rs`：内嵌 `uxp-bridge/` 一键安装/更新/手动目录解析、`bridge.js` 内容差异比对、PS 空闲静默同步与 PS.json 合并。
- `win32_dock.rs`：Win32 `SetWinEventHook` 60–144Hz 帧级跟随、智能置顶吸附、相对位置锁定与焦点归还。

### 前端 `src/`
- `App.tsx`：主界面与 6-Tab 导航（工作台 / 历史 / 供应商 / 设置 / 日志 / 支持）+ 供应商未保存离页守卫。
- `components/ComfyWorkflowModal.tsx`：ComfyUI 零侵入工作流管理与节点字段可视化映射弹窗（支持导入 `.json` / ComfyUI 产出的 `.png` 与手动覆盖映射）。
- `components/SuppliersTab.tsx`：v2 三段式固定壳层供应商面板（窄窗上下固定 / 宽窗左右双栏、已配置拖拽排序、双击改名、空 Key 占位保存、19 模板搜索抽屉、未保存守卫）。
- `components/SupportTab.tsx` & `constants/supportCredits.ts`：「支持」页（免费开源声明、GNU AGPL-3.0 协议与防套皮红线、不提供 API 说明、开放共创入口、微信/支付宝放大灯箱与致谢铭牌墙）。
- `components/ProviderSelect.tsx`：`ProviderIcon`（12 家官方 SVG + 自定义品牌渐变图标）、`resolveBrandTag` 与平台适配说明。
- `components/ModelPicker.tsx` / `ModelSelect.tsx` / `ModelManagerModal.tsx`：可搜索/常用置顶/内联手动添加模型选择器与常用模型管理弹窗。
- `components/OutputWorkbench.tsx` / `CompareModal.tsx` / `MultiCompareModal.tsx`：宽屏双栏工作台、144Hz GPU 滑块对比、按住 `Space` 眨眼对比、多图流式出图与总览网格。
- `components/UpdateModal.tsx` & `components/LogPanel.tsx`：双源在线更新弹窗与运行日志面板。
- `constants/providerTemplates.ts` & `constants/runninghubModels.ts`：19 家内置供应商预设（除 RunningHub 外默认不写死老旧模型，按 Key 实时拉取）与 RunningHub 中文路由映射。
- `stores/runtimeStores.ts`：外部独立日志 Store、余额 SWR 缓存与分模型 EMA 耗时预测。

### 官网与发版脚本
- `docs/`：GitHub Pages 静态官网（含深/浅色切换、Gitee 优先动态拉取最新 Release 下载直链、灯箱预览与开源支持区块）。
- `scripts/`：`sync-version.mjs`（一键同步 5 处版本号）、`build-update-manifest.mjs`、`release-notes.mjs`、`sync-gitee-release.mjs`。
- `uxp-bridge/`：内嵌 Photoshop UXP 插件（`manifest.json` 最低支持 PS `26.0.0`，`bridge.js` 全双工 WebSocket + 0px 闭环回贴 + 自动置于选中图层正上方）。

## 3. 当前完成状态（2027-01-02）

- [x] 全栈性能与闭环：原生 `cbimg` 零拷贝协议、Fast+Sub PNG 捕获、Win32 `SetWinEventHook` 帧级跟随、UXP WebSocket 实时选区推送、0px 闭环回贴到选中图层正上方。
- [x] 零侵入 ComfyUI 工作流引擎与模板库：支持导入 `.json` / ComfyUI PNG、自动图拓扑嗅探与手动映射、FLUX.2 Klein 4B 中文修图/文生图 + SDXL/Flux 5 套模板、`ReferenceLatent` 链式动态多参考图、WS 实时步数进度与安全 `/interrupt` 取消。
- [x] 选区非破坏性蒙版与上下文扩边：支持 0%–60% 上下文扩边捕获、灰度蒙版采集上传与回贴自动蒙版（`0–64px` 羽化），同步透传至 SD WebUI 与 ComfyUI。
- [x] 本地引擎工作台重构与真实显存探测：ComfyUI / SD WebUI 窄屏自适应工作台，顶部状态胶囊统一展示显存占用与队列/进度状态。
- [x] 144Hz 对比与修图闭环：GPU 滑块对比、`Space` 眨眼原图、`Alt+1~4` 快捷回贴、「替换上次图层」、收藏分组永久保留、清晰度序号归档与 30 天过期备份自动清理。
- [x] 多平台与代理能力：19 家预设、RunningHub 中文路由、Tokeness Banana 透传与人民币余额换算、SD WebUI 多 LoRA / Hires.fix、Windows 系统代理实时热切换。
- [x] 供应商面板 v2 重构：三段式固定壳层 + 宽窗左侧目录/右侧双列工作台、已配置拖拽排序、未保存切页/切渠道守卫、允许空 Key 占位保存、非 RunningHub 模板清空过时预设改由实时拉取。
- [x] 全 6 页宽屏工作台自适应：工作台 / 历史左侧分组画廊 / 供应商双列工作台 / 设置左侧分类导航 / 日志全高过滤控制台 / 支持三列声明卡片。
- [x] 内置多版本 Photoshop 一键启动器：自动探测去重便携外层启动器、自定义 `.exe/.lnk/.bat/.cmd`、桌面 `explorer.exe` 委托脱离进程树、启动过渡态提示与可选自动启动。
- [x] 桥接互联提速与余额修复：WS 毫秒级断连感知、快速健康探测与事件唤醒重连、PS 未运行静默更新 `bridge.js`；Tokeness 等中转余额区分明确不支持与瞬时异常。
- [x] 新增「支持」页与品牌升级：统一为 `CanvasBridge · PS AI 修图工具`，内置免费开源与 AGPL-3.0 防套皮声明、不提供 API 声明、开放共创入口、微信/支付宝放大灯箱与致谢铭牌墙。
- [x] 双源自动更新与发布流水线：GitHub 开源主仓 + Gitee 国内高速下载与 `update/latest-cn.json` 自动同步。

## 4. 常用命令

```powershell
# 确保 Cargo 在 PATH 中
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

npm run build                               # 前端类型检查与构建
cargo test --manifest-path src-tauri/Cargo.toml   # Rust 单元测试
npm run tauri dev                           # 开发调试（Vite 1517 + Tauri 窗口）
npm run tauri build -- --bundles nsis       # 本地打包当前用户 NSIS 安装包

# 统一升版本号（5 处联动，勿手动单改）
node scripts/sync-version.mjs 0.1.4
```

安装包命名规范（CI 自动处理，严禁含空格）：`Canvas-Bridge-PS_<版本>_x64-setup.exe`。

## 5. 关键约定

- **安全红线**：本机 API Key 使用 Windows DPAPI 加密存储在 `settings.json`；跨机导出 `.json` 含明文 Key 切勿外泄；`TAURI_SIGNING_PRIVATE_KEY` 仅存于 GitHub Secrets，严禁入库。
- **版本联动**：每次改动 `uxp-bridge/` 或准备发版必须走 `node scripts/sync-version.mjs <版本>` 并在 `CHANGELOG.md` 顶部补充对应章节，详细发版规范见 `docs/release-and-update.md`。
- **数据存储**：图片缓存与归档严格落在「图片保存目录」（`Images`），不要向 `AppData` 写入大图。
