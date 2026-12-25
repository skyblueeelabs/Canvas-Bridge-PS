#!/usr/bin/env node
// 将 package.json 的版本号同步到 Cargo.toml、tauri.conf.json、uxp-bridge/manifest.json 与 uxp-bridge/index.html
// 用法：node scripts/sync-version.mjs [可选新版本号，如 0.2.0]

import fs from "node:fs";
import path from "node:path";

const root = process.cwd();
const pkgPath = path.join(root, "package.json");
const pkg = JSON.parse(fs.readFileSync(pkgPath, "utf8"));
const targetVersion = (process.argv[2] || pkg.version || "").trim().replace(/^v/i, "");

if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(targetVersion)) {
  throw new Error(`无效版本号：${targetVersion}`);
}

if (pkg.version !== targetVersion) {
  pkg.version = targetVersion;
  fs.writeFileSync(pkgPath, `${JSON.stringify(pkg, null, 2)}\n`, "utf8");
}

// 1. src-tauri/tauri.conf.json
const tauriConfPath = path.join(root, "src-tauri", "tauri.conf.json");
const tauriConf = JSON.parse(fs.readFileSync(tauriConfPath, "utf8"));
tauriConf.version = targetVersion;
fs.writeFileSync(tauriConfPath, `${JSON.stringify(tauriConf, null, 2)}\n`, "utf8");

// 2. src-tauri/Cargo.toml (仅更新 [package] 下的第一个 version)
const cargoPath = path.join(root, "src-tauri", "Cargo.toml");
const cargoRaw = fs.readFileSync(cargoPath, "utf8");
const cargoNext = cargoRaw.replace(
  /(\[package\][\s\S]*?\r?\nversion\s*=\s*")([^"]+)(")/,
  `$1${targetVersion}$3`
);
if (cargoNext === cargoRaw && !cargoRaw.includes(`version = "${targetVersion}"`)) {
  throw new Error("未能在 src-tauri/Cargo.toml 中定位 [package] version");
}
fs.writeFileSync(cargoPath, cargoNext, "utf8");

// 3. uxp-bridge/manifest.json
const manifestPath = path.join(root, "uxp-bridge", "manifest.json");
const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
manifest.version = targetVersion;
fs.writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");

// 4. uxp-bridge/index.html
const indexHtmlPath = path.join(root, "uxp-bridge", "index.html");
const indexRaw = fs.readFileSync(indexHtmlPath, "utf8");
const indexNext = indexRaw.replace(
  /(<span class="badge">)v[^<]+(<\/span>)/,
  `$1v${targetVersion}$2`
);
fs.writeFileSync(indexHtmlPath, indexNext, "utf8");

console.log(`已同步全部文件版本号为 v${targetVersion}`);
