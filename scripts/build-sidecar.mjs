#!/usr/bin/env node
// Builds the sidecars (`myaistats-statusline`, `myaistats-mcp`) and copies each to
// src-tauri/binaries/<name>-<target-triple>[.exe], the name Tauri's `externalBin` expects.
//
// Usage: node scripts/build-sidecar.mjs [--debug] [--target <triple>]
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, chmodSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const debug = args.includes("--debug");
const tIdx = args.indexOf("--target");
const target =
  tIdx >= 0
    ? args[tIdx + 1]
    : process.env.TAURI_ENV_TARGET_TRIPLE ||
      execFileSync("rustc", ["-vV"], { encoding: "utf8" })
        .split("\n")
        .find((l) => l.startsWith("host:"))
        .slice(5)
        .trim();

const bins = ["myaistats-statusline", "myaistats-mcp"];
const cargoArgs = ["build"];
for (const b of bins) cargoArgs.push("-p", b);
if (!debug) cargoArgs.push("--release");
if (tIdx >= 0) cargoArgs.push("--target", target);
execFileSync("cargo", cargoArgs, { cwd: root, stdio: "inherit" });

const ext = target.includes("windows") ? ".exe" : "";
const profile = debug ? "debug" : "release";
const outDir = join(root, "src-tauri", "binaries");
mkdirSync(outDir, { recursive: true });
for (const b of bins) {
  const built = tIdx >= 0
    ? join(root, "target", target, profile, `${b}${ext}`)
    : join(root, "target", profile, `${b}${ext}`);
  const out = join(outDir, `${b}-${target}${ext}`);
  copyFileSync(built, out);
  if (!ext) chmodSync(out, 0o755);
  console.log(`sidecar -> ${out}`);
}
