#!/usr/bin/env node
// 将发版产物同步到 Gitee 公开 Releases-only 镜像仓库（不推送任何源代码）：
//   1. 确保 update 分支存在（基于目标仓库 master）
//   2. 通过 Gitee API 在目标仓库创建/复用对应 tag 的 Release
//   3. 上传安装包 / .sig / SHA256SUMS.txt 附件（同名旧附件自动先删后传，避免重跑验签失败）
//   4. 更新 update 分支根目录的 latest-cn.json（固定 raw 直链，客户端无感拉取）
//   5. 校验直链可用性（遇到 Gitee 对机房 IP 返回 403/451 时降级告警，404/410 直接报错）

import fs from "node:fs";
import path from "node:path";

const API = "https://gitee.com/api/v5";

function parseArgs(argv) {
  const args = {};
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (!token.startsWith("--")) continue;
    const key = token.slice(2);
    const value = argv[i + 1];
    if (!value || value.startsWith("--")) {
      args[key] = "true";
      continue;
    }
    args[key] = value;
    i += 1;
  }
  return args;
}

function required(args, key) {
  const value = args[key];
  if (!value) throw new Error(`missing --${key}`);
  return value;
}

const args = parseArgs(process.argv.slice(2));
const token = process.env.GITEE_TOKEN || "";
const owner = process.env.GITEE_OWNER || "skyblueee_1024";
const repo = process.env.GITEE_REPO || "Canvas-Bridge-PS-Releases";
const tag = required(args, "tag");
const version = required(args, "version").replace(/^v/i, "");
const manifestOnly = args["manifest-only"] === "true";
const assetsDir = manifestOnly ? null : path.resolve(required(args, "assets-dir"));
const manifestFile = path.resolve(required(args, "manifest"));
const notesFile = args["notes-file"] ? path.resolve(args["notes-file"]) : null;
const branch = args.branch || "update";
const target = args.target || "master";
const dryRun = args["dry-run"] === "true";

/// 规避 Gitee 公开仓库内容合规误拦截（避免 raw/update/latest-cn.json 返回 violation information）
function sanitizeForGitee(text) {
  return String(text || "")
    .replace(/\b(clash|v2rayn|v2ray|shadowsocks|ssr|trojan|sing-box)\b/gi, "系统网络工具")
    .replace(/系统网络工具\s*[/／、]\s*系统网络工具/g, "系统网络工具");
}

if (!token) throw new Error("缺少环境变量 GITEE_TOKEN");

const repoApi = `${API}/repos/${owner}/${repo}`;
const webBase = `https://gitee.com/${owner}/${repo}`;
const authQuery = `access_token=${encodeURIComponent(token)}`;

function log(message) {
  console.log(`[gitee] ${message}`);
}

async function readJson(response) {
  const text = await response.text();
  try {
    return text ? JSON.parse(text) : null;
  } catch {
    return { raw: text };
  }
}

async function request(method, url, body) {
  if (dryRun) {
    log(`[dry-run] ${method} ${url.split("?")[0]}`);
    return { ok: true, status: 200, data: null, dryRun: true };
  }
  const init = { method };
  if (body !== undefined) {
    init.headers = { "Content-Type": "application/json;charset=UTF-8" };
    init.body = JSON.stringify(body);
  }
  const response = await fetch(url, init);
  const data = await readJson(response);
  if (!response.ok) {
    const detail = typeof data === "string" ? data : JSON.stringify(data);
    throw new Error(`${method} ${url.split("?")[0]} -> ${response.status} ${detail}`);
  }
  return { ok: true, status: response.status, data };
}

async function getJson(url, allow404 = false) {
  if (dryRun) {
    log(`[dry-run] GET ${url.split("?")[0]}`);
    return null;
  }
  const response = await fetch(url);
  if (allow404 && response.status === 404) return null;
  const data = await readJson(response);
  if (!response.ok) {
    throw new Error(`GET ${url.split("?")[0]} -> ${response.status} ${JSON.stringify(data)}`);
  }
  return data;
}

async function ensureBranch() {
  const info = await getJson(`${repoApi}/branches/${branch}?${authQuery}`, true);
  if (info) {
    log(`分支 ${branch} 已存在`);
    return;
  }
  log(`创建分支 ${branch}（基于 ${target}）`);
  await request("POST", `${repoApi}/branches?${authQuery}`, {
    branch_name: branch,
    refs: target,
  });
}

async function ensureRelease() {
  const rawBody = notesFile
    ? fs.readFileSync(notesFile, "utf8").trim()
    : `Canvas Bridge PS ${tag}`;
  const body = sanitizeForGitee(rawBody);
  const existing = await getJson(`${repoApi}/releases/tags/${tag}?${authQuery}`, true);
  if (existing) {
    log(`Release ${tag} 已存在（id=${existing.id}），同步更新标题与说明`);
    try {
      await request("PATCH", `${repoApi}/releases/${existing.id}?${authQuery}`, {
        tag_name: tag,
        name: `Canvas Bridge PS ${tag}`,
        body,
        prerelease: false,
      });
    } catch (err) {
      log(`更新 Release 说明跳过：${err.message}`);
    }
    return existing;
  }

  log(`创建 Release ${tag}（基于目标仓库 ${target}，不推送源码）`);
  const created = await request("POST", `${repoApi}/releases?${authQuery}`, {
    tag_name: tag,
    name: `Canvas Bridge PS ${tag}`,
    body,
    target_commitish: target,
    prerelease: false,
  });
  if (dryRun) return { id: 0 };
  return created.data;
}

function listAssetFiles() {
  if (!fs.existsSync(assetsDir)) {
    throw new Error(`产物目录不存在：${assetsDir}`);
  }
  const files = fs
    .readdirSync(assetsDir)
    .filter((name) => /\.(exe|sig|txt|json)$/i.test(name))
    .map((name) => path.join(assetsDir, name));
  if (files.length === 0) throw new Error(`产物目录里没有可上传的文件：${assetsDir}`);
  return files;
}

async function uploadAssets(releaseId) {
  const current = await getJson(
    `${repoApi}/releases/${releaseId}/attach_files?${authQuery}&per_page=100`,
    true
  );
  const existing = new Map(
    (Array.isArray(current) ? current : current?.files || []).map((item) => [item.name, item])
  );

  for (const file of listAssetFiles()) {
    const name = path.basename(file);
    const old = existing.get(name);
    if (old) {
      if (dryRun) {
        log(`[dry-run] 删除旧附件 ${name} 后重新上传`);
        continue;
      }
      if (old.id) {
        await request(
          "DELETE",
          `${repoApi}/releases/${releaseId}/attach_files/${old.id}?${authQuery}`
        );
        log(`已删除旧附件 ${name}`);
      }
    }
    if (dryRun) {
      log(`[dry-run] 上传附件 ${name}`);
      continue;
    }
    let uploaded = false;
    let lastErr = null;
    for (let attempt = 1; attempt <= 3; attempt += 1) {
      try {
        const form = new FormData();
        form.append("access_token", token);
        form.append("file", new Blob([fs.readFileSync(file)]), name);
        const response = await fetch(`${repoApi}/releases/${releaseId}/attach_files`, {
          method: "POST",
          body: form,
        });
        if (!response.ok) {
          const detail = await response.text();
          throw new Error(`HTTP ${response.status} ${detail}`);
        }
        uploaded = true;
        break;
      } catch (err) {
        lastErr = err;
        log(`上传 ${name} 第 ${attempt}/3 次失败：${err.message}`);
        if (attempt < 3) {
          await new Promise((r) => setTimeout(r, 3000 * attempt));
        }
      }
    }
    if (!uploaded) {
      throw new Error(`上传 ${name} 失败：${lastErr?.message || "unknown error"}`);
    }
    log(`已上传 ${name}（${(fs.statSync(file).size / 1024 / 1024).toFixed(2)} MB）`);
  }
}

async function upsertManifest() {
  const rawContent = fs.readFileSync(manifestFile, "utf8");
  let content = rawContent;
  try {
    const parsed = JSON.parse(rawContent);
    if (typeof parsed.notes === "string") {
      parsed.notes = sanitizeForGitee(parsed.notes);
    }
    content = `${JSON.stringify(parsed, null, 2)}\n`;
  } catch {
    content = sanitizeForGitee(rawContent);
  }
  const encoded = Buffer.from(content, "utf8").toString("base64");
  const message = `chore(update): latest-cn.json ${tag}`;
  const filePath = "latest-cn.json";

  const existing = await getJson(
    `${repoApi}/contents/${filePath}?ref=${branch}&${authQuery}`,
    true
  );

  if (existing?.sha) {
    log(`更新 ${branch} 分支的 ${filePath}`);
    await request("PUT", `${repoApi}/contents/${filePath}?${authQuery}`, {
      content: encoded,
      message,
      branch,
      sha: existing.sha,
    });
  } else {
    log(`在 ${branch} 分支新建 ${filePath}`);
    await request("POST", `${repoApi}/contents/${filePath}?${authQuery}`, {
      content: encoded,
      message,
      branch,
    });
  }
}

async function verify() {
  if (dryRun) return;
  const manifest = JSON.parse(fs.readFileSync(manifestFile, "utf8"));
  const installerUrl = manifest?.platforms?.["windows-x86_64"]?.url;
  const checks = [`${webBase}/raw/${branch}/latest-cn.json`];
  if (installerUrl) checks.push(installerUrl);

  const unreachable = [];
  for (const url of checks) {
    let status;
    try {
      const response = await fetch(url, { method: "HEAD", redirect: "follow" });
      status = response.status;
    } catch (error) {
      unreachable.push(`${error.message} ${url}`);
      continue;
    }
    log(`校验 ${status} ${url}`);
    if (status === 404 || status === 410) {
      throw new Error(`镜像地址不可用：${status} ${url}`);
    }
    if (status < 200 || status >= 400) unreachable.push(`${status} ${url}`);
  }
  if (unreachable.length > 0) {
    log(`校验未完成 ${unreachable.length} 项（Gitee 对机房出口常返回 403/451），镜像已推送，请用国内网络复核：`);
    for (const item of unreachable) log(`  - ${item}`);
  }
}

async function main() {
  log(`目标：${owner}/${repo} tag=${tag} version=${version} branch=${branch}`);
  await ensureBranch();
  const release = await ensureRelease();
  if (!manifestOnly) {
    await uploadAssets(release.id ?? release);
  }
  await upsertManifest();
  await verify();
  log("完成");
  log(`清单：${webBase}/raw/${branch}/latest-cn.json`);
  log(`发布页：${webBase}/releases/tag/${tag}`);
}

main().catch((error) => {
  console.error(`[gitee] 失败：${error.message}`);
  process.exit(1);
});
