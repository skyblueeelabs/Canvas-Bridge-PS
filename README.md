# Canvas-Bridge-PS

面向 Windows Photoshop 的极简 AI 生图与图层回贴伴侣工具（Rust + Tauri 2 + Photoshop UXP 本机桥接）。

## 核心能力

- **精简插件风工作台**
  - 生图 / AI 润饰供应商解耦，支持 OpenAI 兼容中转与 Gemini 协议；
  - 供应商下拉按「已配置 API / 未配置 API」分组，内置国内主流厂商品牌图标与较新示例模型；
  - 模型行内下拉，支持关键词搜索、生图/全部切换、刷新和手动输入模型 ID；
  - 提示词预设、历史提示词（自动记录并持久化，最多 50 条）、一键 AI 润饰；
  - 选区 / 整图捕获，支持自定义画布最大边长（256–4096），支持剪贴板 / 本地多参考图；
  - 张数 1 / 2 / 4，多模型模式可为每一张单独选择供应商和模型；
  - 多任务并发、取消、失败重试；浅色 / 深色主题切换；智能置顶与贴边 PS。
- **多图查看与回贴**
  - 任务级「总览」网格一次查看全部结果；
  - 单图对比弹窗支持底部缩略图切换、原图 ↔ AI 生成分割线拖动对比（双击回中）；
  - 支持贴合选区 / 铺满画布 / 居中置入，自动或手动回贴 Photoshop 新图层。
- **统一图片存储**
  - 图片缓存与备份合并存放在「图片保存目录」，不再在 C 盘 AppData 重复存放大图；
  - `<图片保存目录>/<日期>/<原图名>/` 下保存 `original.png`、`gen_xxx.png`、`task_xxx.json`；
  - 临时捕获图和未归档生图放在同目录 `.cache` 子目录；
  - 旧版 `%APPDATA%\CanvasBridgePS\images` 会在启动时自动迁移到图片保存目录。
- **软件数据与日志**
  - 设置（含 API Key）、历史记录、提示词历史、预设、图片索引存放在「软件数据目录」；
  - 默认目录不可写时自动回退到可写的备选目录，并支持在设置中更改软件数据目录 / 图片保存目录；
  - 运行日志实时显示并写入 `<软件数据目录>\logs\app-YYYY-MM-DD.log`，支持复制日志、打开日志目录；
  - 日志覆盖启动信息、捕获、生成提交/重试/结果、回贴、模型拉取、AI 润饰、桥接超时与插件安装等详细上下文（不记录 API Key）。
- **Photoshop 桥接插件**
  - 插件文件（`uxp-bridge/`）内嵌到主程序，应用内一键安装 / 重新安装 / 手动指定目录；
  - 自动探测标准版与常见便携版 Photoshop 的用户 UXP 目录；
  - 支持边界：Photoshop 2025（26.0）及以上且保留 UXP 插件运行时；更早版本、Web/移动端或裁剪掉 UXP 的绿色版无法加载；
  - 大图捕获上传自动重试、请求超时保护、轻量回传与后端阻塞线程编码；支持「重置桥接」。

## 快速开始

### 终端用户（当前用户安装）

1. 运行安装包 `Canvas Bridge PS_0.1.0_x64-setup.exe`（当前用户安装，不需要管理员权限）；
2. 启动软件，按工作台顶部引导点击「一键安装桥接插件」（自动探测不到时可「手动选择目录」）；
3. 重启 Photoshop，在菜单 **增效工具 → Canvas Bridge 桥接器** 打开面板；
4. 在「供应商」中填写 API Key 后即可使用。

### 开发与构建

```powershell
npm install
npm run tauri dev      # 开发调试
npm run build          # 前端类型检查与构建
cd src-tauri
cargo test             # Rust 单元测试

# 当前用户 NSIS 安装包
npm run tauri build -- --bundles nsis
```

旧版开发用插件安装脚本 `uxp-bridge/install-bridge.ps1` 仍保留作为备用，正常使用应用内「一键安装」即可。

## 数据位置

安装程序默认安装到 `D:\Canvas Bridge PS`（若本机无 D 盘则自动回退到 `%LOCALAPPDATA%\Canvas Bridge PS`），两个数据目录默认**随软件安装目录自动落盘**，并按用途清晰分文件夹存放：

- **软件数据目录（`AppData`）**：默认 `<安装目录>\AppData`（如 `D:\Canvas Bridge PS\AppData`）；安装目录只读时自动回退到 D 盘或用户目录；可在「设置 → 软件数据目录」更改。
  - `settings.json`（API Key 本机通过 Windows DPAPI 自动加密存储，不可直接跨电脑解密）、`history.json`、`presets.json`、`prompt_history.json`、`image_index.json`、`logs\`（自动清理 14 天前旧日志）
- **跨电脑迁移 API 配置**：在「供应商」或「设置」页面点击 **「导出 API 配置」** 生成便携 `.json` 文件，在新电脑点击 **「导入 API 配置」** 即可合并恢复全部供应商、模型与 API Key，导入后本机自动以 DPAPI 加密保存。
- **图片保存目录（`Images`）**：默认 `<安装目录>\Images`（如 `D:\Canvas Bridge PS\Images`），可在「设置 → 图片保存目录」更改（新图片与 `.cache` 立即跟随新目录，旧文件不自动搬家）。
  - `<日期>\<原图名>\original.png`、`gen_xxx.png`、`task_xxx.json`
  - `.cache\`：捕获裁切图与未归档生图
- 旧版位于 C 盘 `%APPDATA%\CanvasBridgePS` 与 `Pictures\CanvasBridgePS` 的历史数据会在启动时自动迁移到新的 `AppData` 与 `Images` 目录。
- 删除 / 清空历史记录只会清理 `.cache` 里的临时文件，已归档到日期目录的 `original.png`、`gen_xxx.png` 会保留。

## 注意事项

- Photoshop 需为 **2025（26.0）及以上** 并保留 UXP 运行时；不依赖正版激活或 Adobe 安装器，但裁剪掉 UXP 的精简版无法加载插件。
- 本机 `settings.json` 中的 API Key 已通过 Windows DPAPI 加密；导出的便携 API 配置文件（`.json`）包含明文 Key 以便跨电脑迁移，请仅保存在个人受信任位置，切勿上传公开仓库或分享给他人。
- 更换「图片保存目录」后旧文件不会自动迁移；如需彻底搬迁，可手动把旧 `日期` 文件夹和 `.cache` 移到新目录，或后续扩展自动迁移功能。
