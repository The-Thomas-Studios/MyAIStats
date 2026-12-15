#!/usr/bin/env node
// Collects the files of one platform's build into dist/ with release names, and builds the
// Windows portable ZIP (F24). Run after `pnpm tauri build` (and scripts/build-sidecar.mjs).
//
// Usage: node scripts/package.mjs windows|linux|macos
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const platform = process.argv[2];
const version = JSON.parse(readFileSync(join(root, "src-tauri", "tauri.conf.json"), "utf8")).version;
const bundle = join(root, "target", "release", "bundle");
const dist = join(root, "dist");
mkdirSync(dist, { recursive: true });

const files = (dir, ext) => (existsSync(dir) ? readdirSync(dir).filter((f) => f.endsWith(ext)).map((f) => join(dir, f)) : []);
const put = (from, name) => {
  copyFileSync(from, join(dist, name));
  console.log(`dist/${name}`);
};
const one = (dir, ext) => {
  const f = files(dir, ext);
  if (f.length !== 1) throw new Error(`expected one ${ext} in ${dir}, found ${f.length}`);
  return f[0];
};

const PORTABLE_README = `MyAIStats ${version} - portable version

All data (database, settings, price cache, plugins, reports, backups and the WebView2 data)
is kept in the "data" folder next to MyAIStats.exe because the file "portable" is here.
Nothing is written to %APPDATA%, %LOCALAPPDATA% or the registry, and "launch at login" is not
available. Delete the "portable" file to use the normal locations instead.

Needs the Microsoft Edge WebView2 runtime, which is part of Windows 10 and 11.

If you install the status-line helper or the MCP server from Settings, the paths written into
Claude Code / Antigravity point to this drive and stop working when the drive is removed or
gets another letter. Install them again in that case.
`;

if (platform === "windows") {
  put(one(join(bundle, "nsis"), ".exe"), `MyAIStats-${version}-windows-x64-setup.exe`);
  const dir = join(dist, "MyAIStats-portable");
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  copyFileSync(join(root, "target", "release", "myaistats.exe"), join(dir, "MyAIStats.exe"));
  for (const bin of ["myaistats-statusline", "myaistats-mcp"]) {
    // Tauri bundles sidecars next to the exe under their plain names.
    const src = files(join(root, "src-tauri", "binaries"), ".exe").find((f) => f.includes(bin));
    if (!src) throw new Error(`missing sidecar ${bin}`);
    copyFileSync(src, join(dir, `${bin}.exe`));
  }
  writeFileSync(join(dir, "portable"), "This file switches MyAIStats to portable mode. Data is kept in .\\data.\r\n");
  writeFileSync(join(dir, "README-portable.txt"), PORTABLE_README.replace(/\n/g, "\r\n"));
  const zip = join(dist, `MyAIStats-${version}-windows-x64-portable.zip`);
  rmSync(zip, { force: true });
  execFileSync("powershell", ["-NoProfile", "-Command", `Compress-Archive -Path '${dir}\\*' -DestinationPath '${zip}'`], { stdio: "inherit" });
  rmSync(dir, { recursive: true, force: true });
  console.log(`dist/${zip.split(/[\\/]/).pop()}`);
} else if (platform === "linux") {
  put(one(join(bundle, "appimage"), ".AppImage"), `MyAIStats-${version}-linux-x86_64.AppImage`);
  put(one(join(bundle, "deb"), ".deb"), `MyAIStats-${version}-linux-amd64.deb`);
} else if (platform === "macos") {
  put(one(join(bundle, "dmg"), ".dmg"), `MyAIStats-${version}-macos.dmg`);
} else {
  console.error("usage: node scripts/package.mjs windows|linux|macos");
  process.exit(2);
}
