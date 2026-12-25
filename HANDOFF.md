# Canvas-Bridge-PS · 交接说明

> 给接手本项目的 AI / 工程师：本文概括项目边界、当前完成状态、运行/构建命令与后续方向。

## 1. 项目定位与版权边界（务必遵守）
- **定位**：面向 Windows Photoshop（含便携版 PS 2026 / 27.x）的极简、独立 **AI 生图 ↔ PS 精准回贴** 伴侣工具。
- **架构**：**Rust + Tauri 2（WebView2 前端 + Win32 智能置顶吸附）** + **Photoshop UXP 桥接插件**（本机 `http://127.0.0.1:27182` 长轮询通信）。
- **功能边界**：只做「选区/整图捕获 + 参考图 → 多供应商/多模型生图 → 对比预览 → 精准回贴 PS 新图层」；不做辉光/打光/滤镜/油画/校色等重型工具。
- **净室版权要求**：100% 独立原创代码，严禁从同级目录 `PS-Fix-Image` 等 GPL 项目复制代码、样式或资源。

## 2. 目录结构

### 后端 `src-tauri/src/`
- `lib.rs`：Tauri 2 入口、全部命令、任务调度与事件（`ps:status`、`task:updated`、`app:log`）。
- `models.rs`：AppSettings、供应商档案、GenerationSlot、任务历史、提示词历史等数据结构。
- `storage.rs`：
  - 软件数据目录解析与兜底写权限检测；
  - 图片缓存与备份统一存放到图片保存目录（`.cache` + `日期/原图名` 归档），通过 `image_index.json` 映射图片 ID → 文件路径；
  - 旧版 C 盘 `AppData\images` 自动迁移、历史/预设/提示词持久化。
- `bridge.rs`：本机 Axum 桥接服务（长轮询、回执、捕获像素上传、图片分发）、重置连接、上传编码放入阻塞线程。
- `providers.rs`：OpenAI 兼容 / Gemini 生图、模型发现、AI 润饰，含请求重试与诊断日志。
- `logger.rs`：持久化日志模块（按天写入 `<软件数据目录>\logs\app-YYYY-MM-DD.log`）并通过 `app:log` 实时推送到前端。
- `plugin_install.rs`：内嵌 UXP 桥接插件的一键安装/手动目录解析、PS.json 合并、旧版本清理。
- `win32_dock.rs`：Win32 置顶吸附、焦点归还、Photoshop 进程路径探测。

### 前端 `src/`
- `App.tsx`：主界面与状态（工作台 / 历史 / 供应商 / 设置 / 日志）。
- `components/ProviderSelect.tsx`：分组供应商下拉与品牌 SVG 图标。
- `components/ModelPicker.tsx` / `ModelSelect.tsx`：工作台模型下拉与多模型行内模型下拉。
- `components/CompareModal.tsx` / `MultiCompareModal.tsx`：单图拖动对比（含缩略图切换）与多图总览网格。
- `components/LogPanel.tsx`：运行日志面板（复制日志、打开日志目录、清空显示）。
- `api.ts` / `types.ts` / `styles.css`。

### Photoshop 桥接插件 `uxp-bridge/`
- `manifest.json`（插件 ID `dev.canvasbridge.ps`，最低 `26.0.0`）、`index.html`、`style.css`、`bridge.js`、`icon.png`。
- `bridge.js` 在构建时由 `plugin_install.rs` 内嵌进主程序；上传重试、请求超时保护、轻量回传。
- `install-bridge.ps1` 为开发/备用脚本，正式流程使用应用内一键安装。

### 打包配置
- `src-tauri/tauri.conf.json` + `src-tauri/nsis/installer-hooks.nsh`：Windows NSIS 当前用户安装（`installMode: currentUser`，默认安装到 `D:\Canvas Bridge PS`，无 D 盘时自动回退，并在安装目录预建 `AppData` 与 `Images` 目录）。
- `src-tauri/capabilities/default.json`：窗口与文件夹/文件保存对话框权限。

## 3. 当前状态（2026-12-25）

- [x] 工作台精简布局：供应商/模型下拉、生图/润饰解耦、AI 润饰、主题切换、智能置顶。
- [x] 多模型按张分配（每张独立供应商与模型）、多图总览与缩略图切换、原图 ↔ AI 拖动对比恢复。
- [x] 提示词预设、历史提示词（自动记录、去重置顶、最多 50 条）。
- [x] 历史记录持久化缩略图、删除记录、打开任务备份文件夹、历史/提示词持久化。
- [x] 图片缓存与备份统一存储到「图片保存目录」，旧 `AppData\images` 自动迁移，删除历史不误删归档。
- [x] 软件数据目录自动兜底（不可写时切换）、设置页支持更改软件数据目录与图片保存目录。
- [x] 桥接插件内嵌、一键安装/重装/手动指定目录、支持标准版与常见便携版用户 UXP 目录探测。
- [x] 桥接稳定性：大图上传重试、请求超时、重置桥接按钮、轻量元数据回传、阻塞线程 PNG 编码。
- [x] 日志增强：详细工作信息 + 持久化按天文件 + `app:log` 实时推送 + 复制日志 / 打开日志目录。
- [x] API Key 安全与跨机迁移：本机 `settings.json` 使用 Windows DPAPI 自动加密保存，并提供「导出 / 导入 API 配置 (.json)」用于跨电脑迁移与合并。
- [x] 桥接与任务加固：移除宽松 CORS 并增加本机 Origin 防护、单实例防双开、端口占用报错提示、回贴目标文档防错贴与等比缩放、`JoinSet` 真取消与 Gemini 多张并发、一键重试、历史原尺寸大图对比与原子写盘。

## 4. 常用命令

```powershell
# 确保 Cargo 在 PATH 中
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

npm run build                               # 前端类型检查与构建
cd src-tauri; cargo test                    # Rust 单元测试
cd ..; npm run tauri dev                    # 开发调试
npm run tauri build -- --bundles nsis       # 当前用户 NSIS 安装包
```

输出：
- 单文件 exe：`src-tauri\target\release\canvas-bridge-ps.exe`
- 安装包：`src-tauri\target\release\bundle\nsis\Canvas Bridge PS_0.1.0_x64-setup.exe`

## 5. 关键约定与后续方向

### 约定
- **本机 API Key 已通过 Windows DPAPI 加密存储在 `settings.json`**；跨电脑迁移请使用应用内「导出 API 配置 / 导入 API 配置 (.json)」，导出的迁移文件含明文 Key 请勿提交或外传。
- 图片缓存必须存放在图片保存目录，不要重新在 AppData 写大图。
- 支持边界：Photoshop 2025（26.0）+ 且保留 UXP 运行时的版本；裁剪掉 UXP 的绿色版无法加载插件。
- 改动 `uxp-bridge/` 后，用户侧需在设置里「重新安装」桥接插件并重启 Photoshop；版本保持与主程序联动。

### 可继续推进
1. Adobe 官方 `.ccx` 签名包与上架/私有分发流程（长期最稳）。
2. 更换「图片保存目录」时自动迁移旧日期目录与 `.cache`。
3. 折叠模式 / 全局热键呼出与更细的桥接诊断面板。
4. 后续增加插件版本升级检测与半自动更新提示。
