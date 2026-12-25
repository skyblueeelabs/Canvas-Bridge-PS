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
  - 多任务并发、取消、失败重试；浅色 / 深色主题切换；智能置顶、贴边 PS 与 **相对位置锁定按比例跟随 PS**（不遮挡图层面板）；
  - 窄窗伴侣模式 ↔ 宽屏双栏「工作台」（左输入控制、右输出舞台）自适应切换。
- **多图查看与回贴**
  - 任务级「总览」网格一次查看全部结果；
  - 单图对比弹窗支持原尺寸大图加载、鼠标滚轮/按钮真缩放（100%–500%）与拖拽平移、底部缩略图切换、原图 ↔ AI 生成分割线拖动对比（双击复原，`Esc`/`←`/`→` 快捷键）；
  - 支持贴合选区 / 铺满画布 / 居中置入与「保持比例」等比缩放，自动或手动回贴 Photoshop 新图层（带目标文档校验防贴错）。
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

- **自动更新与双源镜像**
  - 内置 Tauri 官方 `tauri-plugin-updater`（minisign 签名校验），支持在「设置 → 软件更新」运行时切换更新源：**自动（Gitee 国内镜像优先 → GitHub 兜底）** / **Gitee 国内镜像** / **GitHub**。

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

## 自动更新与双源发版规范（Private 源码仓 + Public 发版仓）

本项目采用 **「私有源码仓 + 公开空壳发版仓（Releases-only）」** 架构，既保证源代码 100% 私有不外泄，又让终端用户无需任何 Token 即可在国内外顺畅自动更新。

### 1. 三仓库分工与更新直链

| 仓库 | 可见性 | 用途与内容 |
| :--- | :---: | :--- |
| `SkyblueeeLabs/Canvas-Bridge-PS`（GitHub） | **Private（私有）** | 唯一源代码仓，存放全部源码、CI 工作流与 Actions Secrets |
| `SkyblueeeLabs/Canvas-Bridge-PS-Releases`（GitHub） | **Public（公开）** | **零源码**，仅放下载页 README 与 GitHub Releases（NSIS 安装包、`.sig`、便携版、`latest.json`、`SHA256SUMS.txt`） |
| `skyblueee_1024/Canvas-Bridge-PS-Releases`（Gitee） | **Public（公开）** | **零源码**，仅放 README、Gitee Releases（NSIS 安装包、`.sig`、`SHA256SUMS.txt`）与 `update` 分支下的 `latest-cn.json` |

客户端内置双源地址（可在「设置 → 软件更新」运行时切换，默认 `auto` 按顺序回退）：
- 国内镜像（优先）：`https://gitee.com/skyblueee_1024/Canvas-Bridge-PS-Releases/raw/update/latest-cn.json`
- GitHub 官方（兜底）：`https://github.com/SkyblueeeLabs/Canvas-Bridge-PS-Releases/releases/latest/download/latest.json`

### 2. 标准发版流程（每次发新版按顺序执行）

```powershell
# ① 一键同步全部 5 处版本号（package.json / Cargo.toml / tauri.conf.json / uxp-bridge/manifest.json / index.html）
node scripts/sync-version.mjs 0.2.0

# ② 在 CHANGELOG.md 顶部补充 "## 0.2.0" 更新说明（CI 会强制校验，缺失会中止发版）

# ③ 本地确认测试与构建无误
npm run build
cargo test --manifest-path src-tauri/Cargo.toml

# ④ 提交代码并打同名 Tag 推送，自动触发 .github/workflows/release.yml
git add -A
git commit -m "chore(release): v0.2.0"
git tag v0.2.0
git push origin main --tags
```

GitHub Actions 收到 `v*` Tag 后会自动执行：校验 Tag 与 `package.json` 版本一致 → 提取 `CHANGELOG.md` → 运行 Rust 单测 → 编译并签名 NSIS 安装包 → 生成同签名的 `latest.json` 与 `latest-cn.json` → 上传草稿到 GitHub 公开 Releases 仓 → 同步附件与 `update/latest-cn.json` 到 Gitee 公开 Releases 仓 → **Gitee 同步成功后**自动把 GitHub Release 转为正式公开。

### 3. Secrets 配置清单（仅配置在私有源码仓 `SkyblueeeLabs/Canvas-Bridge-PS`）

| Secret 名称 | 来源与权限要求 | 安全红线 |
| :--- | :--- | :--- |
| `TAURI_SIGNING_PRIVATE_KEY` | 本机 `C:\Users\admin\.tauri\canvas-bridge-ps.key` 完整内容 | **严禁提交进任何仓库**；务必离线妥善备份，丢失后存量用户无法在线升级 |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | 私钥密码（无密码可不配） | 同上 |
| `RELEASE_REPO_TOKEN` | GitHub Fine-grained PAT，仅授权 `Canvas-Bridge-PS-Releases` 的 `Contents: Read and write` | 最小权限原则，不要给其他私有仓库写权限 |
| `GITEE_TOKEN` | Gitee 私人令牌，勾选 `projects` 权限 | 建议专项目专用，独立令牌互不影响其他项目（如 `CheckinBox-Tools`） |

### 4. 发版规范与避坑提醒（务必遵守，防止走错路）

1. **严禁向两个公开 Releases 仓推送源代码**：Gitee 同步脚本（`scripts/sync-gitee-release.mjs`）仅通过 API 建 Release、传附件与写 `update/latest-cn.json`，绝不要配置 `git push` 源码镜像。
2. **禁止手动改某单个文件的版本号**：必须统一用 `node scripts/sync-version.mjs <版本>`，否则 Tag 与 `package.json` 不一致会直接导致 CI 失败，或漏改 `uxp-bridge/manifest.json` 导致客户端检测不到 PS 桥接插件需要更新。
3. **安装包上传名必须保持无空格**：GitHub Releases 会自动把文件名里的空格转成点号（`.`），导致清单链接 404；`.github/workflows/release.yml` 已统一重命名为 `Canvas-Bridge-PS_<版本>_x64-setup.exe`，不要改回带空格文件名。
4. **Gitee 不支持 `/releases/latest/download/...`（404）**：客户端国内源清单必须固定指向 `update` 分支的 `raw/update/latest-cn.json`，不要修改 `update` 分支名，也不要手动删该分支。
5. **Gitee 镜像不要塞大体积未压缩便携版**：GitHub 海外 Runner 跨境上传 15MB+ 文件到 Gitee 容易触发 5 分钟超时；Gitee 镜像只同步自动更新和国内安装必需的签名 NSIS 安装包（~4.5MB）、`.sig` 与 `SHA256SUMS.txt`（便携版仅放 GitHub）。
6. **不要随意重跑已经公开的 Release 工作流**：发版脚本会先把对应 Tag 的 GitHub Release 设回草稿；若只是 Gitee 偶发抖动失败（此时 GitHub 仍为草稿），可直接 `gh run rerun <run-id> --failed` 重试；若要修线上小问题请直接发下一个补丁版本（如 `v0.1.1`）。
7. **修改了 `uxp-bridge/` 插件代码时**：记得升级版本号发版；用户在线更新重启后，顶部会自动弹出「桥接插件版本需要更新」提示，点一键更新并重启 Photoshop 即可生效。

详细配置说明另见 [docs/release-and-update.md](docs/release-and-update.md)。

## 注意事项

- Photoshop 需为 **2025（26.0）及以上** 并保留 UXP 运行时；不依赖正版激活或 Adobe 安装器，但裁剪掉 UXP 的精简版无法加载插件。
- 本机 `settings.json` 中的 API Key 已通过 Windows DPAPI 加密；导出的便携 API 配置文件（`.json`）包含明文 Key 以便跨电脑迁移，请仅保存在个人受信任位置，切勿上传公开仓库或分享给他人。
- 更换「图片保存目录」后旧文件不会自动迁移；如需彻底搬迁，可手动把旧 `日期` 文件夹和 `.cache` 移到新目录，或后续扩展自动迁移功能。
