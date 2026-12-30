<div align="center">

<img src="./docs/images/icon.png" alt="Canvas Bridge PS" width="84" height="84" />

# CanvasBridge · PS AI 修图工具

**多源自由切换 · 0px 精准回贴 · 纯本地开源（AGPL-3.0）——不卖 API、不抽水、不设中转服务器**
**我们只为 Photoshop 装上精准的「手脚」，「大脑」由你自带云端 API 或本地 SD 自由接管**
（Windows Photoshop 2025 / 26.0+ · Rust + Tauri 2 + UXP 本机桥接）

[![License: AGPL v3](https://img.shields.io/badge/License-AGPL--3.0-f59e0b?style=for-the-badge)](./LICENSE)
[![国内镜像站](https://img.shields.io/badge/国内镜像站-免代理直连-10b981?style=for-the-badge)](https://1j8rgqux2ygtj.space.mcode.cn)
[![官网](https://img.shields.io/badge/官网-GitHub%20Pages-6366f1?style=for-the-badge)](https://skyblueeelabs.github.io/Canvas-Bridge-PS/)
[![GitHub Releases](https://img.shields.io/github/v/release/skyblueeelabs/Canvas-Bridge-PS?style=for-the-badge&color=06b6d4&label=Releases)](https://github.com/skyblueeelabs/Canvas-Bridge-PS/releases/latest)
[![Gitee 国内镜像](https://img.shields.io/badge/国内下载-Gitee%20Releases-c71d23?style=for-the-badge)](https://gitee.com/skyblueee_1024/Canvas-Bridge-PS-Releases/releases)

> **双官网入口**：国内用户推荐直接访问 **国内镜像站**（[https://1j8rgqux2ygtj.space.mcode.cn](https://1j8rgqux2ygtj.space.mcode.cn)，国内免代理直连，自动拉取 Gitee 最新直链安装包）；海外或开启代理环境可访问 **官网**（[https://skyblueeelabs.github.io/Canvas-Bridge-PS/](https://skyblueeelabs.github.io/Canvas-Bridge-PS/)）。（MiniMax Space 部署标识：`node_id: 478129896026889`，原地更新保持原域名不变）

</div>

---

## 项目定位：只提供「手脚」，不卖 API

Canvas Bridge PS 是一个**纯本地效率工具**，没有任何官方云端中转服务器、不卖积分、不绑账号、不对 API 抽成：

- **我们负责「手脚」（纯本地执行）**：PS 选区毫秒捕获、0px 误差闭环回贴到当前选中图层正上方、Win32 `SetWinEventHook` 帧级跟随不挡图层、144Hz 缩放与按住 `Space` 眨眼对比、清晰度序号归档与到期自动清理、API Key 本机 DPAPI 加密。
- **你来决定「大脑」（算力与模型自由接入）**：所有请求由本机直连你自己配置的云端 API（OpenAI / Gemini / 国内主流厂商 / RunningHub / 兼容中转站），或者**零成本直连本机运行的 Stable Diffusion WebUI / Forge**。

> [!IMPORTANT]
> **关于多平台适配性与实测状态的坦诚说明**
> 本项目虽然已按标准接口协议接入了 17 家内置供应商预设（含自定义、RunningHub 与本地 SD WebUI / Forge），但受限于个人账号、额度与本机硬件环境，**尚未对所有平台和模型逐一做完真机全量实测**，部分渠道可能仍存在参数差异、接口变动或边缘报错，不一定开箱即完美可用。详细状态见下方适配矩阵——**非常欢迎各位同好实测后提交 [Issue](https://github.com/skyblueeelabs/Canvas-Bridge-PS/issues)（附上「日志」页复制的报错信息）或 PR 一起完善！**

### 平台与环境适配状态

| 类别 | 目标平台 / 协议 | 当前实测状态 | 说明 |
| :--- | :--- | :---: | :--- |
| **宿主环境** | Windows x64 + Photoshop 2025 (26.0+) | ✅ **已充分实测** | 日常主力环境，0px 闭环回贴、图层归位、Win32 帧级跟随均已反复实测 |
| **云端中转 / 兼容** | OpenAI 兼容中转（如 Tokeness / NewAPI / OneAPI） | ✅ **已高频实测** | 已实测 Banana / Gemini 透传、GPT-Image 1K/2K/4K、人民币汇率余额查询 |
| **工作流平台** | RunningHub（OpenAPI v2 官方生图端点） | ✅ **已实测** | 已实测官方生图端点、中文名映射与 RH 币/钱包余额查询 |
| **对话润饰（官方直连）** | DeepSeek / 小米 MiMo / 美团 LongCat 等 | ✅ **已实测全通** | DeepSeek（`deepseek-flash` / `deepseek-v4-pro` + `/user/balance` 余额）与小米 MiMo（`mimo-v2.6-flash` / `mimo-v2.6-pro-ultraspeed` + `/v1/platform/balance` 余额 + 自动过滤语音模型）均已真机实测通过 |
| **其他官方直连预设** | OpenAI / Gemini / 百炼 / 火山方舟 / 智谱 / 硅基流动 / 混元 / Kimi / MiniMax | 🧪 **已按文档接入，待逐一实测** | 均按公开 API 协议实现，但尚未逐家全量真机跑通；遇报错欢迎提 Issue 秒修 |
| **本地算力** | Stable Diffusion WebUI / Forge (`--api`) | 🧪 **实验性（仅 Mock 单测）** | 已接入文生图/图生图、多 LoRA、采样器/调度器/VAE/Hires.fix，暂未在真 GPU 环境完整实测，欢迎 SD 玩家实测反馈 |
| **其他系统** | macOS / 精简版无 UXP 的 Photoshop | 🚧 **暂未支持** | 当前仅面向 Windows x64 与保留 UXP 运行时的 PS 2025+ |

## 界面与效果示例

<p align="center">
  <img src="./docs/images/real-workbench.png" alt="Canvas Bridge PS 宽屏双栏工作台真实截图" width="100%" />
</p>

| 窄窗伴侣模式（贴身不挡 PS 图层） | 历史工作台（左侧收藏分组 + 多列画廊） | 供应商 v2 工作台（17 家预设 + 双列表单） |
| :---: | :---: | :---: |
| <img src="./docs/images/real-companion.png" alt="窄窗伴侣模式真实截图" width="100%" /> | <img src="./docs/images/real-history.png" alt="历史收藏分组真实截图" width="100%" /> | <img src="./docs/images/real-suppliers.png" alt="供应商管理真实截图" width="100%" /> |

<p align="center">
  <img src="./docs/images/showcase-precision.jpg" alt="0px 局部修改前后对比" width="88%" />
</p>

## 核心能力

- **0 像素误差闭环回贴 & 局部修图防变形**
  - 重写 UXP 回贴引擎：解耦缩放与像素平移，暂存/恢复活动选区，最多 4 轮实测步进增益自校准，彻底消除非 72 DPI（如 300 DPI）文档偏移；日志实时输出 `DPI / 目标 / 实际 / 误差=(Δx,Δy,Δw,Δh)` 核验；
  - Gemini / Imagen 在「自动」比例下按选区宽高比智能匹配最贴近比例；
  - 按需开启「**锁形保边**」开关，图生图时自动附加防变形/保轮廓/保原画风约束（不污染输入框原文）；
  - 「AI 润饰」拆分为文生图与局部修图两套专用规则，内置 8 套高频修图预设并支持一键「恢复内置」。
- **三段式供应商管理与官方图标体验**
  - 生图 / AI 润饰供应商解耦，支持 OpenAI 兼容中转、Gemini 原生、RunningHub 与本地 SD WebUI / Forge；
  - 窄窗采用「顶部固定已配置/模板区 + 中间独立滚动表单 + 底部常驻保存栏」，宽屏自动切换左右双栏；支持已配置胶囊拖拽排序、双击直达改名、未保存切页/切渠道防丢守卫与允许空 Key 占位保存；
  - 内置 17 家供应商预设（常用 8 家排序为：自定义、本地 SD、DeepSeek、小米 MiMo、LongCat、蚂蚁数科、Tokeness、RunningHub，外加 9 家更多预设与抽屉搜索），采用正版官方 SVG 品牌图标离线打包无外链；
  - 除 RunningHub 保留内置路由目录外，其余模板不再硬编码易过时模型——填 Key 后点击「⚡ 测试并拉取模型」实时拉取可用模型，搭配紧凑可搜索 `ModelPicker`、常用模型管理与内联手动添加；
  - 提示词清空与历史提示词清空均带二次确认弹窗，历史提示词（最多 50 条）支持逐条单独删除；
  - 选区 / 整图捕获（自定义最大边长 256–4096）+ 剪贴板/本地多参考图；张数 1 / 2 / 4 多模型按张分配并发生成；
  - 智能置顶、贴边 PS 与 **相对位置锁定按比例跟随 PS**（不遮挡图层面板）；全 6 页支持「窄窗贴身伴侣 ↔ 宽屏桌面工作台」自适应切换（工作台双栏、历史左侧分组画廊、供应商目录双列表单、设置分类侧栏、日志级别/关键词过滤控制台、支持三列声明卡片）。
- **内置多版本 Photoshop 一键启动与极速互联**
  - 自动探测本机注册表、常见目录与便携版外层启动器（自动去重），支持在设置中自定义 `.exe / .lnk / .bat / .cmd` 启动方式与「打开本工具时自动启动默认 PS」（默认关闭）；
  - 通过 Windows 桌面 `explorer.exe`（`IShellDispatch2`）委托启动，完全脱离本工具进程树与 Job Object，避免便携版退出清理受干扰；
  - UXP 插件支持 WebSocket 实时双工 + 快速健康探测与事件 0ms 唤醒重连，关闭 PS 后毫秒级感知断开状态，且在 PS 未运行时自动静默同步更新内置桥接脚本。
- **内置「支持」页：免费开源声明、开放共创与致谢**
  - 明确展示永久免费声明、GNU AGPL-3.0 防闭源套皮倒卖红线与「不提供 API」说明；
  - 聚合 GitHub 主仓 / Issue / PR 共创快捷入口，内置自愿咖啡赞赏（微信/支付宝点击放大）与「为爱发电」致谢铭牌墙。
- **收藏分组、多图对比与网络容错**
  - 生成结果图右上角一键星标收藏提示词与模型组合；历史页支持自定义分组（新建 / 重命名 / 删除 / 折叠区块展示）与关键词检索，收藏记录永久保留不受 80 条清理与清空历史影响；
  - 任务级「总览」网格 + 单图对比弹窗（原尺寸大图、100%–500% 滚轮真缩放与拖拽平移、原图分割线拖动对比）；
  - 结果图下载支持 3 次原地重试 + 代理异常时自动 `no_proxy()` 直连兜底，内置 Windows 系统根证书（`rustls-tls-native-roots`），报错展开真实根因且不泄露签名 URL 参数；余额查询严格区分明确不支持与瞬时异常，工作台始终支持一键重试。
- **统一图片存储与数据安全**
  - 图片缓存（`.cache`）与按 `<日期>/<原图名>/` 归档的 `original.png`、`gen_xxx.png`、`task_xxx.json` 统一存放在「图片保存目录」；
  - 设置（API Key 本机 Windows DPAPI 加密）、历史、收藏分组、提示词历史、预设与日志存放在「软件数据目录」，支持一键导出/导入便携 JSON 跨电脑迁移。
- **Photoshop 桥接插件与双源自动更新**
  - `uxp-bridge/` 内嵌主程序，支持一键安装/更新与手动指定 UXP 目录（支持 Photoshop 2025 / 26.0+ 且保留 UXP 运行时）；
  - 内置 Tauri 官方 `tauri-plugin-updater`（minisign 签名校验），支持在「设置 → 软件更新」切换更新源：**自动（Gitee 国内镜像优先 → GitHub 兜底）** / **Gitee 国内镜像** / **GitHub**。

## 快速开始

### 终端用户（当前用户安装）

1. 前往 [国内镜像站（国内免代理直连）](https://1j8rgqux2ygtj.space.mcode.cn)、[官网](https://skyblueeelabs.github.io/Canvas-Bridge-PS/)、[Gitee 国内镜像](https://gitee.com/skyblueee_1024/Canvas-Bridge-PS-Releases/releases) 或 [GitHub Releases](https://github.com/skyblueeelabs/Canvas-Bridge-PS/releases/latest) 下载最新 `Canvas-Bridge-PS_<版本>_x64-setup.exe`（当前用户安装，无需管理员权限）；
2. 启动软件，按工作台顶部引导点击「一键安装桥接插件」（自动探测不到时可「手动选择目录」）；
3. 重启 Photoshop，在菜单 **增效工具 → Canvas Bridge 桥接器** 打开面板；
4. 在「供应商」中选择模板、填写 API Key，点「⚡ 测试并拉取模型」选好模型并保存即可使用。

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
- 删除 / 清空历史记录只会清理未收藏任务的 `.cache` 临时文件，**已收藏记录与已归档到日期目录的图片均永久保留**。

## 开源协议与双源发版规范

本项目采用 **GNU AGPL-3.0** 协议正式开源，完整条款见 [LICENSE](./LICENSE)：
- 欢迎个人免费使用、学习、二次开发与提交 PR；
- **任何基于本项目修改后的再分发、换皮打包或对外提供服务，均须严格遵守 AGPL-3.0 协议并同步公开完整源代码，禁止闭源换皮商业倒卖**。

### 1. 仓库分工与更新直链

| 仓库 | 平台 / 可见性 | 用途与内容 |
| :--- | :---: | :--- |
| `skyblueeelabs/Canvas-Bridge-PS` | **GitHub · Public（AGPL-3.0）** | 唯一开源主仓：全部源码、CI 工作流、GitHub Pages 官网（`docs/`）与 GitHub Releases（NSIS 安装包、`.sig`、便携版、`latest.json`、`SHA256SUMS.txt`） |
| `skyblueee_1024/Canvas-Bridge-PS-Releases` | **Gitee · Public** | 国内高速下载镜像：Gitee Releases（NSIS 安装包、`.sig`、`SHA256SUMS.txt`）与 `update` 分支 `latest-cn.json` |

客户端与推广双官网 / 双更新源地址（可在「设置 → 软件更新」切换更新源，默认 `auto` 按顺序回退）：
- 国内镜像站（免代理直连，优先对接 Gitee 下载）：`https://1j8rgqux2ygtj.space.mcode.cn`
- 官网（GitHub Pages）：`https://skyblueeelabs.github.io/Canvas-Bridge-PS/`
- 国内更新源（优先）：`https://gitee.com/skyblueee_1024/Canvas-Bridge-PS-Releases/raw/update/latest-cn.json`
- GitHub 更新源（兜底）：`https://github.com/skyblueeelabs/Canvas-Bridge-PS/releases/latest/download/latest.json`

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

### 3. Secrets 配置清单（配置在主仓 `skyblueeelabs/Canvas-Bridge-PS`）

| Secret 名称 | 来源与权限要求 | 安全红线 |
| :--- | :--- | :--- |
| `TAURI_SIGNING_PRIVATE_KEY` | 本机 `<用户目录>\.tauri\canvas-bridge-ps.key` 完整内容 | **严禁提交进任何仓库**；务必离线妥善备份，丢失后存量用户无法在线升级 |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | 私钥密码（无密码可不配） | 同上 |
| `GITEE_TOKEN` | Gitee 私人令牌，勾选 `projects` 权限 | 建议专项目专用，独立令牌互不影响其他项目 |

### 4. 发版规范与避坑提醒（务必遵守，防止走错路）

1. **严禁向两个公开 Releases 仓推送源代码**：Gitee 同步脚本（`scripts/sync-gitee-release.mjs`）仅通过 API 建 Release、传附件与写 `update/latest-cn.json`，绝不要配置 `git push` 源码镜像；GitHub 公开仓也仅放静态官网（`docs/`）与 README。
2. **禁止手动改某单个文件的版本号**：必须统一用 `node scripts/sync-version.mjs <版本>`，否则 Tag 与 `package.json` 不一致会直接导致 CI 失败，或漏改 `uxp-bridge/manifest.json` 导致客户端检测不到 PS 桥接插件需要更新。
3. **安装包上传名必须保持无空格**：GitHub Releases 会自动把文件名里的空格转成点号（`.`），导致清单链接 404；`.github/workflows/release.yml` 已统一重命名为 `Canvas-Bridge-PS_<版本>_x64-setup.exe`，不要改回带空格文件名。
4. **Gitee 不支持 `/releases/latest/download/...`（404）**：客户端国内源清单必须固定指向 `update` 分支的 `raw/update/latest-cn.json`，不要修改 `update` 分支名，也不要手动删该分支。
5. **Gitee 镜像不要塞大体积未压缩便携版**：GitHub 海外 Runner 跨境上传 15MB+ 文件到 Gitee 容易触发 5 分钟超时；Gitee 镜像只同步自动更新和国内安装必需的签名 NSIS 安装包（~4.5MB）、`.sig` 与 `SHA256SUMS.txt`（便携版仅放 GitHub）。
6. **不要随意重跑已经公开的 Release 工作流**：发版脚本会先把对应 Tag 的 GitHub Release 设回草稿；若只是 Gitee 偶发抖动失败（此时 GitHub 仍为草稿），可直接 `gh run rerun <run-id> --failed` 重试；若要修线上小问题请直接发下一个补丁版本（如 `v0.1.2`）。
7. **修改了 `uxp-bridge/` 插件代码时**：记得升级版本号发版；用户在线更新重启后，顶部会自动弹出「桥接插件版本需要更新」提示，点一键更新并重启 Photoshop 即可生效。
8. **Gitee 内容合规避坑**：`CHANGELOG.md` 中避免写入代理工具具体品牌名，防止 `raw/update/latest-cn.json` 触发 Gitee 审核拦截；`scripts/sync-gitee-release.mjs` 已内置自动脱敏，如需秒级单独重刷 Gitee 清单可直接手动触发 `.github/workflows/refresh-gitee-manifest.yml`。

详细配置说明另见 [docs/release-and-update.md](docs/release-and-update.md)。

## 注意事项

- Photoshop 需为 **2025（26.0）及以上** 并保留 UXP 运行时；不依赖正版激活或 Adobe 安装器，但裁剪掉 UXP 的精简版无法加载插件。
- 本机 `settings.json` 中的 API Key 已通过 Windows DPAPI 加密；导出的便携 API 配置文件（`.json`）包含明文 Key 以便跨电脑迁移，请仅保存在个人受信任位置，切勿上传公开仓库或分享给他人。
- 更换「图片保存目录」后旧文件不会自动迁移；如需彻底搬迁，可手动把旧 `日期` 文件夹和 `.cache` 移到新目录。
- 商标声明：本文档及软件界面涉及的第三方品牌名称与图标仅用于标识接口兼容关系，其商标权归各自权利方所有，与本项目无官方关联或背书。
