#!/usr/bin/env node
// 从 CHANGELOG.md 提取指定版本的更新说明
// 用法：node scripts/release-notes.mjs --version 0.2.0 --output latest-notes.md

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

const args = parseArgs(process.argv.slice(2));
const version = (args.version || "").trim().replace(/^v/i, "");
const changelogPath = path.resolve(args.changelog || "CHANGELOG.md");
const outputPath = args.output ? path.resolve(args.output) : null;

if (!version) throw new Error("缺少 --version");
if (!fs.existsSync(changelogPath)) {
  throw new Error(`未找到更新日志文件：${changelogPath}`);
}

const raw = fs.readFileSync(changelogPath, "utf8").replace(/\r\n/g, "\n");
const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const headingRe = new RegExp(`^##\\s+v?${escaped}(?:\\b.*)?$`, "m");
const match = headingRe.exec(raw);
if (!match) {
  throw new Error(`CHANGELOG.md 中未找到版本 ## ${version} 的更新说明段落`);
}

const start = match.index + match[0].length;
const rest = raw.slice(start);
const nextHeading = rest.search(/\n##\s+/);
const section = (nextHeading >= 0 ? rest.slice(0, nextHeading) : rest).trim();

if (!section) {
  throw new Error(`CHANGELOG.md 中版本 ${version} 的更新说明为空`);
}

if (outputPath) {
  fs.mkdirSync(path.dirname(outputPath), { recursive: true });
  fs.writeFileSync(outputPath, `${section}\n`, "utf8");
  console.log(`已提取 v${version} 更新说明到 ${outputPath}`);
} else {
  process.stdout.write(`${section}\n`);
}
