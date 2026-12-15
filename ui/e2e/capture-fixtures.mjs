// Records one response per API command from the demo bridge into e2e/fixtures/api.json.
// Usage: cargo run -p myaistats-core --example serve -- --demo, `pnpm dev`, then
// `node e2e/capture-fixtures.mjs`. The data is synthetic (demo generator), never real usage.
import { chromium } from "@playwright/test";
import { writeFileSync } from "node:fs";

const base = process.env.BASE || "http://localhost:1420";
const routes = ["", "tokens", "tools", "savings", "time", "projects", "sessions", "limits", "wrapped", "city", "reports", "achievements", "sources", "settings"];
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
await browser.close();
// Keep the fixture small: a page of sessions is enough for the table.
if (out.sessions?.rows) out.sessions.rows = out.sessions.rows.slice(0, 40);
if (out.settings_get) out.settings_get.onboarded = true;
if (out.code_stats?.recent) out.code_stats.recent = out.code_stats.recent.slice(0, 30);
writeFileSync(new URL("./fixtures/api.json", import.meta.url), JSON.stringify(out, null, 1) + "\n");
console.log(Object.keys(out).sort().join(" "));
