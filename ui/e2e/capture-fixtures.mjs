// Records one response per API command from the demo bridge into e2e/fixtures/api.json.
// Usage: cargo run -p myaistats-core --example serve -- --demo, `pnpm dev`, then
// `node e2e/capture-fixtures.mjs`. The data is synthetic (demo generator), never real usage.
// With INCOGNITO=1 the backend's incognito mode is turned on for the capture (and off again
// afterwards) and the answers go to e2e/fixtures/api-incognito.json.
import { chromium } from "@playwright/test";
import { writeFileSync } from "node:fs";

const base = process.env.BASE || "http://localhost:1420";
const incognito = process.env.INCOGNITO === "1";
const api = async (cmd, body = {}) => {
  const r = await fetch(`${base}/api/${cmd}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  return (await r.json()).data;
};
const setIncognito = async (on) => {
  const s = await api("settings_get");
  await api("settings_set", { settings: { ...s, incognito: on } });
};
if (incognito) await setIncognito(true);
const routes = ["", "tokens", "tools", "savings", "agents", "efficiency", "time", "projects", "sessions", "limits", "wrapped", "city", "reports", "achievements", "sources", "settings"];
const out = {};
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
page.on("response", async (res) => {
  const m = new URL(res.url()).pathname.match(/^\/api\/(\w+)$/);
  if (!m || out[m[1]]) return;
  try {
    out[m[1]] = (await res.json()).data ?? null;
  } catch {
    /* ignore */
  }
});
const settle = async () => {
  await page.waitForLoadState("networkidle");
  await page.waitForTimeout(800);
};
await page.goto(`${base}/#/`);
await settle();
const welcome = page.getByRole("button", { name: "Got it" });
await welcome.click({ timeout: 6000 }).catch(() => {});
for (const r of routes) {
  await page.goto(`${base}/#/${r}`);
  await settle();
}
// Views behind a click: the Code tab of Projects and a session drawer with its Code tab.
await page.goto(`${base}/#/projects`);
await settle();
await page.getByRole("radio", { name: "Code" }).click();
await settle();
await page.goto(`${base}/#/sessions`);
await settle();
await page.getByTestId("session-row").first().click();
await settle();
await page.getByRole("radio", { name: "Code" }).click();
await settle();
await page.getByRole("radio", { name: "Agents & health" }).click();
await settle();
await browser.close();
if (incognito) await setIncognito(false);
// Keep the fixture small: a page of sessions is enough for the table.
if (out.sessions?.rows) out.sessions.rows = out.sessions.rows.slice(0, 40);
if (out.settings_get) out.settings_get.onboarded = true;
if (out.efficiency) {
  const e = out.efficiency;
  e.context.parts = e.context.parts.slice(0, 8);
  e.context.tips = e.context.tips.slice(0, 4);
  e.unused.items = e.unused.items.slice(0, 8);
}
if (out.code_stats?.recent) out.code_stats.recent = out.code_stats.recent.slice(0, 30);
writeFileSync(new URL(incognito ? "./fixtures/api-incognito.json" : "./fixtures/api.json", import.meta.url), JSON.stringify(out, null, 1) + "\n");
console.log(Object.keys(out).sort().join(" "));
