import { chromium } from "@playwright/test";
const out = "/tmp/claude-0/s/539410280533/scratchpad/exports";
const forceGif = process.argv[2] === "gif";
const b = await chromium.launch();
const ctx = await b.newContext({ viewport: { width: 1440, height: 1000 }, acceptDownloads: true });
if (forceGif) await ctx.addInitScript(() => { delete window.MediaRecorder; });
const p = await ctx.newPage();
p.on("pageerror", (e) => console.log("PAGEERR", String(e)));
await p.goto("http://localhost:1420/");
const got = p.getByRole("button", { name: "Got it" });
if (await got.isVisible({ timeout: 3000 }).catch(() => false)) await got.click();
await p.getByRole("link", { name: "Wrapped" }).click();
await p.waitForSelector("[data-testid=wrapped-canvas]");
console.log("path:", await p.getByTestId("wrapped-video-path").getAttribute("data-path"));
const grab = async (id, timeout) => {
  const t0 = Date.now();
  const [d] = await Promise.all([p.waitForEvent("download", { timeout }), p.getByTestId(id).click()]);
  const f = `${out}/${d.suggestedFilename()}`;
  await d.saveAs(f);
  console.log(id, f, `${((Date.now() - t0) / 1000).toFixed(1)}s`);
};
if (!forceGif) {
  await grab("wrapped-png", 30000);
  await grab("wrapped-zip", 60000);
}
await grab("wrapped-video", 240000);
await b.close();
