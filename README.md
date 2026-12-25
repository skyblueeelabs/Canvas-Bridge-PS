# Canvas-Bridge-PS

面向 Photoshop 的极简、纯净、100% 净室原创 AI 生图与图层回贴伴侣工具。

## 定位与边界

只把 **「PS 画布/选区捕获 ↔ 多站点/自定义 AI 生图 ↔ 精准回贴新图层」** 做到极致：

- **Rust + Tauri 2（系统 WebView2）桌面端**：
  - 彻底脱离 UXP 主文档的 CSS 限制与原生 `<select>` 自动收起缺陷。
  - **Win32 智能置顶吸附**：仅在 Photoshop 处于前台时浮于 PS 上方，切到微信/浏览器自动让位；支持一键贴边吸附、跟随 PS 移动、提交/回贴后自动将焦点还给 PS。
  - **多站点协议引擎**：支持 OpenAI 兼容中转（`/v1/models?limit=100`、`/v1/images/generations`、`/v1/images/edits`）、OpenAI 官方、Google Gemini / Imagen 官方与自定义 Gemini 中转。
  - **全链路修图工作流**：选区/整图一键捕获、剪贴板 `Ctrl+V` / 本地多参考图、可搜索模型弹窗、提示词预设、多任务并发与取消、原图↔AI 图拖动对比、自动或一键按选区坐标回贴 PS 新图层。
- **Photoshop 极简桥接插件（`uxp-bridge/`，插件 ID `dev.canvasbridge.ps`）**：
  - 完全依据 Adobe 官方公开 UXP Photoshop API 从零编写。
  - 通过本机 `http://127.0.0.1:27182` 长轮询通信，只负责读取文档信息、捕获选区/画布像素、将生成图精准置入为新图层。

## 快速开始

### 1. 安装 PS 极简桥接插件
```powershell
powershell -ExecutionPolicy Bypass -File .\uxp-bridge\install-bridge.ps1
```
重启 Photoshop，在菜单 **增效工具 → Canvas Bridge 桥接器** 打开小状态条即可。

### 2. 开发运行 / 构建 EXE
```powershell
npm install
npm run tauri dev     # 开发调试
npm run tauri build   # 编译独立安装包与单文件 exe
```
