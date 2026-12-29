# 自动更新与双源发版指南（GitHub 开源主仓 + Gitee 国内镜像）

## 架构概览

- **GitHub 开源主仓（AGPL-3.0）**：`skyblueeelabs/Canvas-Bridge-PS`（Public，存放全部源码、CI 工作流、GitHub Pages 官网 `docs/` 与 GitHub Releases 安装包 / `.sig` / `latest.json`）
- **Gitee 国内镜像发版仓**：`skyblueee_1024/Canvas-Bridge-PS-Releases`（Public，仅放 Releases 安装包附件 + `update` 分支 `latest-cn.json`）

客户端支持在「设置 → 软件更新」运行时切换更新源：
- **自动（默认）**：Gitee 国内镜像优先，失败自动回退 GitHub；
- **Gitee 国内镜像**：仅查 Gitee `update/latest-cn.json`；
- **GitHub**：仅查 GitHub `releases/latest/download/latest.json`。

## Secrets 配置清单（在 `skyblueeelabs/Canvas-Bridge-PS` 配置）

在仓库 **Settings → Secrets and variables → Actions** 配置：
- `TAURI_SIGNING_PRIVATE_KEY`：本机私钥文件 `<用户目录>\.tauri\canvas-bridge-ps.key` 的完整内容（**切勿提交进仓库**）
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`：若生成私钥时设置了密码则填写，否则留空
- `GITEE_TOKEN`：Gitee 私人令牌（勾选 `projects` 权限）

> GitHub Releases 直接使用工作流内置 `GITHUB_TOKEN`（`permissions: contents: write`），无需额外配置 PAT。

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

- **上传资产统一无空格文件名**（`Canvas-Bridge-PS_<版本>_x64-setup.exe`），避免 GitHub 自动将空格转为 `.` 导致 `latest.json` 404。
- **Gitee 不支持 `/releases/latest/download`**，客户端固定读取 `update` 分支 `raw/update/latest-cn.json`，勿删除或改名 `update` 分支。
- **Gitee 镜像仅上传签名 NSIS 安装包 + `.sig` + `SHA256SUMS.txt`**，不上传未压缩的大体积便携版 exe，防止海外 Runner 跨境上传超时。
- **Gitee 更新说明内容合规**：`CHANGELOG.md` 中避免写入代理工具品牌名；`scripts/sync-gitee-release.mjs` 已内置自动脱敏，如需秒级单独重刷 Gitee 清单可直接手动触发 `.github/workflows/refresh-gitee-manifest.yml`。
- **不要重跑已公开的 Release**；若发布中途 Gitee 失败（GitHub 尚在草稿状态），可用 `gh run rerun <run-id> --failed` 重试。
- **签名私钥务必离线备份且绝不提交进仓库**。
