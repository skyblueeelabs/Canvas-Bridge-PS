<div align="center">

<img src="./docs/images/icon.png" alt="Canvas Bridge PS" width="84" height="84" />

# CanvasBridge · PS AI 修图工具

**零侵入 ComfyUI 工作流 · 多源云端自由切换 · 0px 精准回贴 · 纯本地开源（AGPL-3.0）**
**我们只为 Photoshop 装上精准的「手脚」，「大脑」由你自带本地 ComfyUI / SD 或云端 API 自由接管**
（Windows Photoshop 2025 / 26.0+ · Rust + Tauri 2 + UXP 本机桥接）

[English](./README.md) | **简体中文**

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
- **你来决定「大脑」（算力与模型自由接入）**：
  - **本地 ComfyUI（零自定义节点侵入）**：无需在 ComfyUI 中安装任何插件或 Python 自定义节点，直连 `http://127.0.0.1:8188`，导入任意 `Workflow → Export (API)` `.json` 或 **ComfyUI 生成的 `.png` 原图**，自动嗅探正负提示词、`LoadImage`、Seed、Steps、CFG、Denoise 与输出节点，支持 WebSocket 实时步数进度、显存状态监控与真正中断释放显卡（`/interrupt`）。内置开箱模板见 [workflows/](./workflows/README.md)。
  - **本地 SD WebUI / Forge (`--api`)**：免 Key 直连、多 LoRA 权重滑块、采样器/调度器/VAE/Hires.fix。
  - **19 家内置供应商预设**：覆盖自定义、ComfyUI、SD WebUI / Forge、OpenAI / Gemini / 国内主流厂商 / RunningHub / 兼容中转站，填 Key 即可直连。

> [!IMPORTANT]
> **关于多平台适配性与实测状态的坦诚说明**
> 本项目虽然已按标准接口协议接入了 19 家内置供应商预设（含自定义、ComfyUI、RunningHub 与 SD WebUI / Forge），但受限于个人账号、额度与本机硬件环境，**尚未对所有平台和模型逐一做完真机全量实测**，部分渠道可能仍存在参数差异、接口变动或边缘报错。详细状态见下方适配矩阵——**非常欢迎各位同好实测后提交 [Issue](https://github.com/skyblueeelabs/Canvas-Bridge-PS/issues)（附上「日志」页复制的报错信息）或 PR（包括分享 ComfyUI 工作流 JSON）一起完善！**

### 平台与环境适配状态

| 类别 | 目标平台 / 协议 | 当前实测状态 | 说明 |
| :--- | :--- | :---: | :--- |
| **宿主环境** | Windows x64 + Photoshop 2025 (26.0+) | ✅ **已充分实测** | 日常主力环境，0px 闭环回贴、图层归位、Win32 帧级跟随均已反复实测 |
| **云端中转 / 兼容** | OpenAI 兼容中转（如 Tokeness / NewAPI / OneAPI） | ✅ **已高频实测** | 已实测 Banana / Gemini 透传、GPT-Image 1K/2K/4K、人民币汇率余额查询 |
| **工作流平台** | RunningHub（OpenAPI v2 官方生图端点） | ✅ **已实测** | 已实测官方生图端点、中文名映射与 RH 币/钱包余额查询 |
| **对话润饰（官方直连）** | DeepSeek / 小米 MiMo / 美团 LongCat 等 | ✅ **已实测全通** | DeepSeek 与小米 MiMo 润饰与余额查询均已真机实测通过 |
| **ComfyUI** | 本地 / 远程 ComfyUI（零自定义节点） | ✅ **已实测（FLUX.2 Klein 4B / SDXL）** | 已验证导入 `.json`/`.png`、节点自动嗅探+手动映射、动态多参考图、WS 实时步数进度、显存监控与 `/interrupt` 安全取消 |
| **其他官方直连预设** | OpenAI / Gemini / 百炼 / 火山方舟 / 智谱 / 硅基流动 / 混元 / Kimi / MiniMax | 🧪 **已按文档接入，待逐一实测** | 均按公开 API 协议实现，遇报错欢迎提 Issue 秒修 |
| **本地 SD WebUI** | Stable Diffusion WebUI / Forge (`--api`) | 🧪 **实验性（仅 Mock 单测）** | 已接入文生图/图生图、多 LoRA、采样器/调度器/VAE/Hires.fix，欢迎 SD 玩家实测反馈 |
| **其他系统** | macOS / 精简版无 UXP 的 Photoshop | 🚧 **暂未支持** | 当前仅面向 Windows x64 与保留 UXP 运行时的 PS 2025+ |

## 界面与效果示例

<p align="center">
  <img src="./docs/images/real-workbench.png" alt="Canvas Bridge PS 宽屏双栏工作台真实截图" width="100%" />
</p>

| 窄窗伴侣模式（贴身不挡 PS 图层） | 历史工作台（左侧收藏分组 + 多列画廊） | 供应商 v2 工作台（19 家预设 + 双列表单） |
| :---: | :---: | :---: |
| <img src="./docs/images/real-companion.png" alt="窄窗伴侣模式真实截图" width="100%" /> | <img src="./docs/images/real-history.png" alt="历史收藏分组真实截图" width="100%" /> | <img src="./docs/images/real-suppliers.png" alt="供应商管理真实截图" width="100%" /> |

<p align="center">
  <img src="./docs/images/showcase-precision.jpg" alt="0px 局部修改前后对比" width="88%" />
</p>

## 核心能力

- **零侵入本地 ComfyUI 工作流引擎**
  - **无需安装任何 ComfyUI 自定义节点**：直连 `http://127.0.0.1:8188`（自动绕过系统代理，也支持远程/局域网地址与可选 Token/Basic 鉴权）；
  - **支持导入 `.json` 与 `.png` 原图**：既支持 ComfyUI 开启 Dev Mode 后导出的 `Workflow → Export (API)` JSON，也支持直接选取 ComfyUI 生成的 PNG 原图自动提取内嵌 `prompt` 工作流；
  - **图拓扑智能嗅探 + 下拉手动映射**：自动沿采样器连线向上游追溯正负提示词（兼容 `FluxGuidance` / SDXL / Qwen-Image-Edit / ControlNet）、`LoadImage` 主图与参考图、Seed / Steps / CFG / Denoise / 宽高与输出节点，同时支持任意节点字段下拉覆盖；
  - **WebSocket 实时节点与步数进度 + 真正中断释放显卡**：实时显示当前执行节点与采样步数（如 `KSampler 14/20 (70%)`）；顶部状态胶囊实时展示显卡显存占用与队列数；点「取消」同步向 ComfyUI 发送 `/queue` 删除与 `/interrupt` 中断。
- **0 像素误差闭环回贴 & 局部修图防变形**
  - 重写 UXP 回贴引擎：解耦缩放与像素平移，暂存/恢复活动选区，最多 4 轮实测步进增益自校准，彻底消除非 72 DPI（如 300 DPI）文档偏移；
  - 自动置于当前选中图层正上方（含同图层组内），支持「替换上次图层」与按需开启「**锁形保边**」。
- **三段式供应商管理与全 6 页宽屏工作台**
  - 生图 / AI 润饰供应商解耦，内置 19 家预设（含 ComfyUI 与 SD WebUI / Forge），支持已配置胶囊拖拽排序、双击直达改名、未保存防丢守卫与空 Key 占位保存；
  - 窄窗伴侣贴身跟随 PS，拉大窗口自动切换宽屏桌面工作台（工作台双栏、历史左侧分组画廊、供应商目录双列表单、设置分类侧栏、日志过滤控制台、支持三列声明卡片）。
- **内置多版本 Photoshop 一键启动与极速互联**
  - 自动探测注册表、磁盘与便携版外层启动器，通过 Windows `explorer.exe`（`IShellDispatch2`）脱离进程树拉起；
  - UXP 插件支持 WebSocket 实时双工推送、毫秒级断连感知与 PS 空闲静默更新内置桥接脚本。
- **统一图片存储、数据安全与双源自动更新**
  - 图片缓存（`.cache`）与按 `<日期>/<原图名>/` 归档存放在「图片保存目录」，软件设置与 API Key（Windows DPAPI 加密）存放在「软件数据目录」，支持一键导出/导入便携 JSON 跨机迁移；
  - 内置 Tauri 官方签名自动更新（Gitee 国内镜像优先 → GitHub 兜底）。

## 快速开始

### 终端用户（当前用户安装）

1. 前往 [国内镜像站（国内免代理直连）](https://1j8rgqux2ygtj.space.mcode.cn)、[官网](https://skyblueeelabs.github.io/Canvas-Bridge-PS/)、[Gitee 国内镜像](https://gitee.com/skyblueee_1024/Canvas-Bridge-PS-Releases/releases) 或 [GitHub Releases](https://github.com/skyblueeelabs/Canvas-Bridge-PS/releases/latest) 下载最新 `Canvas-Bridge-PS_<版本>_x64-setup.exe`（无需管理员权限）；
2. 启动软件，按工作台顶部引导点击「一键安装桥接插件」（自动探测不到时可「手动选择目录」）；
3. 重启 Photoshop，在菜单 **增效工具 → Canvas Bridge 桥接器** 打开面板；
4. 在「供应商」中选择模板：
   - **ComfyUI**：选「ComfyUI」（默认 `http://127.0.0.1:8188`），点「管理工作流」导入 `Export (API)` JSON 或 ComfyUI 生成的 PNG 原图即可使用；
   - **云端 API**：填写 API Key，点「⚡ 测试并拉取模型」选好模型并保存即可使用。

### 开发与构建

```powershell
npm install
npm run tauri dev                                 # 开发调试
npm run build                                     # 前端类型检查与构建
cargo test --manifest-path src-tauri/Cargo.toml   # Rust 单元与 Mock E2E 测试
npm run tauri build -- --bundles nsis             # 当前用户 NSIS 安装包
```

参与贡献（包括无代码投稿 ComfyUI 工作流模板）请查看 [CONTRIBUTING.md](./CONTRIBUTING.md) 与 [workflows/README.md](./workflows/README.md)。

## 开源协议与发版规范

本项目采用 **GNU AGPL-3.0** 协议正式开源（详见 [LICENSE](./LICENSE)），发版与双源自动更新详细配置见 [docs/release-and-update.md](./docs/release-and-update.md)。
