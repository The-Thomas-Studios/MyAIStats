#!/usr/bin/env node
// Takes the screenshots in docs/screenshots from DEMO MODE ONLY (synthetic data, never real logs).
//
// 1. cargo run -p myaistats-core --example serve -- --demo     (dev bridge on 127.0.0.1:1421)
// 2. pnpm --dir ui dev                                          (UI on 127.0.0.1:1420)
// 3. node scripts/screenshots.mjs [--base http://127.0.0.1:1420] [--only name,name]
//
// The script refuses to run unless the bridge reports the demo database, so a bridge started on
// real data can never end up in the docs.
import { createRequire } from "node:module";
import { mkdirSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const require = createRequire(join(root, "ui", "package.json"));
const { chromium } = require("@playwright/test");

const args = process.argv.slice(2);
const opt = (name, def) => (args.includes(name) ? args[args.indexOf(name) + 1] : def);
const base = opt("--base", "http://127.0.0.1:1420");
const only = opt("--only", "")?.split(",").filter(Boolean) ?? [];
const out = join(root, "docs", "screenshots");
mkdirSync(out, { recursive: true });

async function api(cmd, body = {}) {
  const res = await fetch(`${base}/api/${cmd}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  const json = await res.json();
  if (!json.ok) throw new Error(`${cmd}: ${json.error}`);
  return json.data;
}

const info = await api("app_info");
if (!String(info.dbPath ?? "").endsWith("demo.db")) {
  console.error(`refusing: the bridge is not in demo mode (database ${info.dbPath})`);
  process.exit(1);
}
const original = await api("settings_get");

/** name, route, settings overrides, optional page action before the shot */
const SHOTS = [
  ["overview-dark", "/", { theme: "dark" }],
  ["overview-light", "/", { theme: "light" }],
  ["overview-ru", "/", { theme: "dark", language: "ru" }],
  ["tokens", "/tokens", { theme: "dark" }],
  ["tools", "/tools", { theme: "dark" }],
  ["time", "/time", { theme: "dark" }],
  ["projects", "/projects", { theme: "dark" }],
  ["sessions", "/sessions", { theme: "dark" }],
  ["savings", "/savings", { theme: "dark" }],
  ["limits", "/limits", { theme: "dark" }],
  ["achievements", "/achievements", { theme: "dark" }],
  [
    "city",
    "/city",
    { theme: "dark" },
    async (p) => {
      // Headless Chromium renders in software, so Auto would pick the lowest quality.
      await p.getByTestId("city-quality").selectOption("high");
      await p.waitForTimeout(3500);
    },
  ],
  ["wrapped", "/wrapped", { theme: "dark" }],
  ["sources", "/sources", { theme: "dark" }],
  ["settings", "/settings", { theme: "dark" }],
  ["incognito", "/projects", { theme: "dark", incognito: true }],
  [
    "palette",
    "/",
    { theme: "dark" },
    async (p) => {
      await p.keyboard.press("Control+k");
      await p.getByTestId("palette-input").fill("ses");
      await p.waitForTimeout(400);
    },
  ],
  ["theme-dark", "/", { theme: "dark" }],
  ["theme-light", "/", { theme: "light" }],
  ["theme-neon", "/", { theme: "neon" }],
  ["theme-terminal", "/", { theme: "terminal" }],
  ["theme-pastel", "/", { theme: "pastel" }],
];

const browser = await chromium.launch();
try {
  for (const [name, route, overrides, action] of SHOTS) {
    if (only.length && !only.includes(name)) continue;
    await api("settings_set", {
      settings: { ...original, onboarded: true, language: "en", incognito: false, accent: "", ...overrides },
    });
    const ctx = await browser.newContext({
      viewport: { width: 1440, height: 900 },
      deviceScaleFactor: 2,
      reducedMotion: "reduce",
      colorScheme: "dark",
    });
    const page = await ctx.newPage();
    await page.goto(`${base}/#${route}`);
    await page.waitForLoadState("networkidle");
    await page.waitForTimeout(1200);
    if (action) await action(page);
    await page.screenshot({ path: join(out, `${name}.png`) });
    await ctx.close();
    console.log(`docs/screenshots/${name}.png`);
  }
} finally {
  await api("settings_set", { settings: original });
  await browser.close();
}
