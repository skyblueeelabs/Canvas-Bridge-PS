# 自动更新与双源发版指南（私有源码仓 + 公开 Releases-only 仓）

## 架构概览

- **GitHub 私有源码仓**：`SkyblueeeLabs/Canvas-Bridge-PS`（Private，存放全部源码与发版工作流）
- **GitHub 公开发版仓**：`SkyblueeeLabs/Canvas-Bridge-PS-Releases`（Public，**零源码**，仅放 README + Releases 安装包 / `.sig` / `latest.json`）
- **Gitee 公开镜像发版仓**：`skyblueee_1024/Canvas-Bridge-PS-Releases`（Public，**零源码**，仅放 README + Releases 附件 + `update` 分支 `latest-cn.json`）

客户端支持在「设置 → 软件更新」运行时切换更新源：
- **自动（默认）**：Gitee 国内镜像优先，失败自动回退 GitHub；
- **Gitee 国内镜像**：仅查 Gitee `update/latest-cn.json`；
- **GitHub**：仅查 GitHub `releases/latest/download/latest.json`。

## 首次配置清单（只需做一次）

1. **创建 3 个仓库**：
   - GitHub Private：`SkyblueeeLabs/Canvas-Bridge-PS`（推送本仓库源码）
   - GitHub Public：`SkyblueeeLabs/Canvas-Bridge-PS-Releases`（初始化一份简单 README 即可，保持 `main` 分支）
   - Gitee Public：`skyblueee_1024/Canvas-Bridge-PS-Releases`（勾选初始化 README，保持 `master` 分支；`update` 分支会在首次发版时由脚本自动创建）

2. **在私有源码仓 `SkyblueeeLabs/Canvas-Bridge-PS` 配置 GitHub Secrets**（Settings → Secrets and variables → Actions）：
   - `TAURI_SIGNING_PRIVATE_KEY`：本机私钥文件 `C:\Users\admin\.tauri\canvas-bridge-ps.key` 的完整内容（**切勿提交进仓库**）
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`：若生成私钥时设置了密码则填写，否则留空
   - `RELEASE_REPO_TOKEN`：对 `SkyblueeeLabs/Canvas-Bridge-PS-Releases` 具有 `Contents: Read and write` 权限的 GitHub PAT（Fine-grained PAT 仅勾选该公开发版仓最安全）
   - `GITEE_TOKEN`：Gitee 私人令牌（勾选 `projects` 权限）

## 日常发版流程

```powershell
# 1. 统一更新 5 处版本号（package.json / Cargo.toml / tauri.conf.json / manifest.json / index.html）
node scripts/sync-version.mjs 0.2.0

# 2. 在 CHANGELOG.md 顶部补充 "## 0.2.0" 更新说明（CI 会强制校验）

# 3. 提交并打 tag 推送，自动触发 GitHub Actions 构建、签名、同步 Gitee 并公开发布
git add -A
git commit -m "chore(release): v0.2.0"
git tag v0.2.0
git push origin main --tags
```

## 关键避坑提醒

- **绝不向两个公开 Releases 仓推送源代码**（`sync-gitee-release.mjs` 仅走 Gitee API，不 `git push` 源码）。
- **上传资产统一无空格文件名**（`Canvas-Bridge-PS_<版本>_x64-setup.exe`），避免 GitHub 自动将空格转为 `.` 导致 `latest.json` 404。
- **Gitee 不支持 `/releases/latest/download`**，客户端固定读取 `update` 分支 `raw/update/latest-cn.json`，勿删除或改名 `update` 分支。
- **Gitee 镜像仅上传签名 NSIS 安装包 + `.sig` + `SHA256SUMS.txt`**，不上传未压缩的大体积便携版 exe，防止海外 Runner 跨境上传超时。
- **不要重跑已公开的 Release**；若发布中途 Gitee 失败（GitHub 尚在草稿状态），可用 `gh run rerun <run-id> --failed` 重试。
- **私钥 `C:\Users\admin\.tauri\canvas-bridge-ps.key` 务必离线备份且绝不提交进仓库**。

