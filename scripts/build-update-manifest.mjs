#!/usr/bin/env node
// 生成 Tauri updater 清单（latest.json / latest-cn.json）
// 两份清单共用同一份 NSIS 安装包 minisign 签名，仅下载 URL 前缀不同。

import fs from "node:fs";
import path from "node:path";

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
const version = required(args, "version").replace(/^v/i, "");
const repo = required(args, "repo");
const assetsDir = path.resolve(required(args, "assets-dir"));
const notesFile = path.resolve(required(args, "notes-file"));
const publishedAt = args["published-at"] || new Date().toISOString();
const output = path.resolve(args.output || "latest.json");
const assetBaseUrl = (args["asset-base-url"] || "").replace(/\/+$/, "");

const files = fs.readdirSync(assetsDir);
const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const versionPattern = new RegExp(`_${escaped}_`);

const nsis =
  files.find(
    (name) =>
      versionPattern.test(name) &&
      /_x64-setup\.exe$/i.test(name) &&
      !/^uninstall/i.test(name)
  ) ||
  files.find(
    (name) => /_x64-setup\.exe$/i.test(name) && !/^uninstall/i.test(name)
  );

if (!nsis) {
  throw new Error(`未在 ${assetsDir} 找到 NSIS x64 安装包 (*_x64-setup.exe)`);
}

const sigName = `${nsis}.sig`;
if (!files.includes(sigName)) {
  throw new Error(`缺少 updater 签名文件：${sigName}`);
}
const signature = fs.readFileSync(path.join(assetsDir, sigName), "utf8").trim();
if (!signature) {
  throw new Error(`签名文件为空：${sigName}`);
}

const url = assetBaseUrl
  ? `${assetBaseUrl}/${encodeURIComponent(nsis)}`
  : `https://github.com/${repo}/releases/download/v${version}/${encodeURIComponent(nsis)}`;

const notes = fs.readFileSync(notesFile, "utf8").trim();
if (!notes) {
  throw new Error(`更新说明为空：${notesFile}`);
}

const timestamp = Date.parse(publishedAt);
if (Number.isNaN(timestamp)) {
  throw new Error(`无效 --published-at：${publishedAt}`);
}

const manifest = {
  version,
  notes,
  pub_date: new Date(timestamp).toISOString(),
  platforms: {
    "windows-x86_64": { signature, url },
    "windows-x86_64-nsis": { signature, url },
  },
};

fs.mkdirSync(path.dirname(output), { recursive: true });
fs.writeFileSync(output, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
console.log(`已生成更新清单 ${output} -> ${url}`);
