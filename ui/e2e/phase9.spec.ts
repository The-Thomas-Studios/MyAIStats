import { expect, test } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import { bodiesOf, mockApi } from "./mock";

const unlocked = fixtures.achievements.filter((a) => a.unlockedAt != null).map((a) => a.id);

test("achievements page shows every badge and which are unlocked", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/achievements");
  const badges = page.getByTestId("achievement");
  await expect(badges).toHaveCount(fixtures.achievements.length);
  await expect(page.locator('[data-testid=achievement][data-unlocked="1"]')).toHaveCount(unlocked.length);
});

test("a newly unlocked achievement shows a toast once", async ({ page }) => {
  expect(unlocked.length).toBeGreaterThan(1);
  const [fresh, ...seen] = unlocked;
  await page.addInitScript((ids) => localStorage.setItem("myaistats.achievements.seen", JSON.stringify(ids)), seen);
  await mockApi(page);
  await page.goto("/#/");
  await expect(page.getByTestId("achievement-toast")).toHaveCount(1);
  const stored = await page.evaluate(() => JSON.parse(localStorage.getItem("myaistats.achievements.seen") ?? "[]") as string[]);
  expect(stored).toContain(fresh);
});

test("wrapped plays cards and exports a PNG", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/wrapped");
  const canvas = page.getByTestId("wrapped-canvas");
  await expect(canvas).toBeVisible();
  await expect(canvas).toHaveAttribute("data-card", "intro");
  await page.getByTestId("wrapped-play").click(); // pause
  await page.getByTestId("wrapped-next").click();
  await expect(canvas).toHaveAttribute("data-card", "tokens");
  await expect(page.getByTestId("wrapped-index")).toHaveText(/^2 \/ \d+$/);
  await expect(page.getByTestId("wrapped-video-path")).toHaveAttribute("data-path", /^(mp4|webm|gif)$/);
  const [download] = await Promise.all([page.waitForEvent("download"), page.getByTestId("wrapped-png").click()]);
  expect(download.suggestedFilename()).toMatch(/^MyAIStats-Wrapped-\d{4}-02-tokens-story\.png$/);
});

test("wrapped asks for the chosen month and saves the hide-projects toggle", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/wrapped");
  await page.getByRole("radio", { name: "Month" }).click();
  const month = fixtures.wrapped_periods.months[1];
  await page.getByTestId("wrapped-month").selectOption(month);
  await expect
    .poll(() => bodiesOf(calls, "wrapped").some((b) => b.year === +month.slice(0, 4) && b.month === +month.slice(5, 7)))
    .toBe(true);
  await page.getByRole("switch", { name: "Hide project names" }).click();
  await expect.poll(() => bodiesOf(calls, "settings_set").at(-1)?.settings).toMatchObject({ exportHideProjects: true });
});

test("data export downloads the chosen dataset with the current filters", async ({ page }) => {
  const calls = await mockApi(page, { data_export: { rows: 2, bytes: 20, path: null, content: "a,b\n1,2\n" } });
  await page.goto("/#/settings");
  await page.getByTestId("export-dataset").selectOption("daily");
  await page.locator("#data").getByRole("radio", { name: "JSON" }).click();
  await page.locator("#data").getByRole("radio", { name: "All data" }).click();
  const [download] = await Promise.all([page.waitForEvent("download"), page.getByTestId("export-data").click()]);
  expect(download.suggestedFilename()).toBe("myaistats-daily.json");
  const body = bodiesOf(calls, "data_export")[0];
  expect(body).toMatchObject({ dataset: "daily", format: "json", all: true });
  await expect(page.getByTestId("data-msg")).toContainText("Exported 2 rows");
});

test("deleting all data needs the confirmation word", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/settings");
  await page.getByTestId("wipe-open").click();
  const confirm = page.getByTestId("wipe-confirm");
  await expect(confirm).toBeDisabled();
  await page.getByTestId("wipe-input").fill("nope");
  await expect(confirm).toBeDisabled();
  await page.getByTestId("wipe-input").fill("delete");
  await confirm.click();
  await expect.poll(() => calls.filter((c) => c === "wipe_all").length).toBe(1);
});

const reportList = [
  { week: "2026-W50", fromDay: 20794, toDay: 20800, createdAt: 0, tokens: 2_000_000, cost: 12.5, prevTokens: 1_000_000, prevCost: 10 },
  { week: "2026-W49", fromDay: 20787, toDay: 20793, createdAt: 0, tokens: 1_000_000, cost: 10, prevTokens: 0, prevCost: 0 },
];
const rendered = (week: string) => ({
  markdown: `# MyAIStats weekly report ${week}\n`,
  html: `<!DOCTYPE html>\n<html lang="en"><head><title>${week}</title></head><body><h1>MyAIStats weekly report ${week}</h1></body></html>`,
  mdName: `MyAIStats-week-${week}.md`,
  htmlName: `MyAIStats-week-${week}.html`,
});

test("reports screen lists weeks, shows one and saves it as Markdown", async ({ page }) => {
  const calls = await mockApi(page, { reports: reportList, report_render: rendered("2026-W50") });
  await page.goto("/#/reports");
  await expect(page.getByTestId("report-item")).toHaveCount(2);
  await expect(page.getByTestId("report-item").first()).toContainText("+100%");
  await expect(page.frameLocator("[data-testid=report-frame]").locator("h1")).toHaveText("MyAIStats weekly report 2026-W50");
  await page.getByTestId("report-item").nth(1).click();
  await expect(page.getByTestId("report-week")).toHaveText("2026-W49");
  await expect.poll(() => bodiesOf(calls, "report_render").some((b) => b.week === "2026-W49" && b.lang === "en")).toBe(true);
  const [download] = await Promise.all([page.waitForEvent("download"), page.getByTestId("report-save-md").click()]);
  expect(download.suggestedFilename()).toBe("MyAIStats-week-2026-W50.md");
});

test("reports screen without reports explains the schedule", async ({ page }) => {
  await mockApi(page, { reports: [] });
  await page.goto("/#/reports");
  await expect(page.getByTestId("reports-empty")).toContainText("every Sunday at 20:00");
});

test("weekly report settings save day, hour and folder", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/settings");
  await page.getByTestId("report-day").selectOption("4");
  await page.getByLabel("Report hour").selectOption("9");
  await page.getByTestId("report-folder").fill("/home/demo/reports");
  await page.getByTestId("report-folder").blur();
  await expect
    .poll(() => {
      const last = bodiesOf(calls, "settings_set").at(-1)?.settings as Record<string, unknown> | undefined;
      return last && [last.reportDay, last.reportHour, last.reportFolder];
    })
    .toEqual([4, 9, "/home/demo/reports"]);
});

test("README card settings preview the card and download it in the browser", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/settings");
  await expect(page.getByTestId("card-preview")).toBeVisible();
  await expect(page.getByTestId("card-size")).toContainText("KB");
  await expect(page.getByTestId("card-snippet")).toHaveText("![MyAIStats](myaistats.svg)");
  await page.locator("#card").getByRole("radio", { name: "Light" }).click();
  await expect
    .poll(() => (bodiesOf(calls, "settings_set").at(-1)?.settings as Record<string, unknown> | undefined)?.cardTheme)
    .toBe("light");
  await expect.poll(() => bodiesOf(calls, "card_svg").some((b) => b.theme === "light")).toBe(true);
  const [download] = await Promise.all([page.waitForEvent("download"), page.getByTestId("card-save").click()]);
  expect(download.suggestedFilename()).toBe("myaistats.svg");
});

test("city shows the year in 3D with a tooltip, exports STL and PNG and remembers the quality", { tag: "@webgl" }, async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  const stl = { name: "myaistats-city-2026.stl", triangles: 12, size: [180, 22, 45], base64: btoa("MyAIStats city 2026") };
  const calls = await mockApi(page, { city_stl: stl });
  await page.goto("/#/city");
  const area = page.getByTestId("city-canvas");
  await expect(area.locator("canvas")).toBeVisible({ timeout: 15_000 });
  expect(Number(await area.getAttribute("data-days"))).toBeGreaterThan(100);
  // Frames are being drawn.
  await expect.poll(async () => Number(await page.getByTestId("city-fps").getAttribute("data-fps")), { timeout: 10_000 }).toBeGreaterThan(0);
  // Hover a building once the intro animation has finished.
  await page.waitForTimeout(2500);
  const box = (await area.boundingBox())!;
  let shown = false;
  for (let x = 0.3; x <= 0.75 && !shown; x += 0.05)
    for (let y = 0.4; y <= 0.7 && !shown; y += 0.05) {
      await page.mouse.move(box.x + box.width * x, box.y + box.height * y);
      shown = await page.getByTestId("city-tooltip").isVisible();
    }
  expect(shown).toBe(true);
  await expect(page.getByTestId("city-tooltip")).toContainText("Tokens");
  await page.getByRole("radio", { name: "Log" }).click();
  await expect.poll(() => (bodiesOf(calls, "settings_set").at(-1)?.settings as Record<string, unknown> | undefined)?.cityScale).toBe("log");
  const [stlFile] = await Promise.all([page.waitForEvent("download"), page.getByTestId("city-stl").click()]);
  expect(stlFile.suggestedFilename()).toBe("myaistats-city-2026.stl");
  expect(bodiesOf(calls, "city_stl").at(-1)).toMatchObject({ year: 2026, cityMetric: "tokens", scale: "log" });
  const [pngFile] = await Promise.all([page.waitForEvent("download"), page.getByTestId("city-png").click()]);
  expect(pngFile.suggestedFilename()).toBe("myaistats-city-2026.png");
  // Quality: detected by default, a manual choice is remembered.
  await expect(page.getByTestId("city-quality")).toHaveValue("auto");
  await page.getByTestId("city-quality").selectOption("high");
  await expect(area).toHaveAttribute("data-quality", "high");
  expect(await page.evaluate(() => localStorage.getItem("myaistats.cityQuality"))).toBe("high");
  expect(errors).toEqual([]);
});

const interopPreview = {
  origin: "ccusage",
  format: "ccusage daily",
  total: { rows: 4, tokens: 5000, cost: 2 },
  fileTokens: 5000,
  fileCost: 2,
  added: { rows: 3, tokens: 4000, cost: 1.5 },
  sessionsListed: { rows: 0, tokens: 0, cost: 0 },
  covered: { rows: 1, tokens: 1000, cost: 0.5 },
  overlap: { rows: 0, tokens: 0, cost: 0 },
  duplicate: { rows: 0, tokens: 0, cost: 0 },
  undated: { rows: 0, tokens: 0, cost: 0 },
  fromDay: 20449,
  toDay: 20455,
  tools: ["claude_code"],
  prices: 0,
  needsTool: true,
};

test("ccusage and Tokscale files: preview, pick the tool, import, list and export", async ({ page }) => {
  const calls = await mockApi(page, {
    interop_preview: { name: "ccusage-daily.json", preview: interopPreview },
    interop_import: interopPreview,
    interop_batches: [
      {
        id: 1,
        origin: "ccusage",
        format: "ccusage daily",
        fileName: "ccusage-daily.json",
        importedAt: Date.now(),
        total: interopPreview.total,
        used: interopPreview.added,
        undated: interopPreview.undated,
      },
    ],
    interop_export: { text: '{"daily":[]}', bytes: 12, name: "tokscale-graph.json" },
  });
  await page.goto("/#/sources");
  await page.getByTestId("interop-file").setInputFiles({ name: "ccusage-daily.json", mimeType: "application/json", buffer: Buffer.from('{"daily":[]}') });
  await expect(page.getByTestId("interop-preview")).toBeVisible();
  await expect(page.getByTestId("interop-added")).toHaveAttribute("data-rows", "3");
  await expect(page.getByTestId("interop-covered")).toHaveAttribute("data-rows", "1");
  expect(bodiesOf(calls, "interop_preview")[0]).toMatchObject({ text: '{"daily":[]}', name: "ccusage-daily.json" });
  await page.getByTestId("interop-tool").selectOption("codex");
  await expect.poll(() => bodiesOf(calls, "interop_preview").at(-1)?.tool).toBe("codex");
  await page.getByTestId("interop-import").click();
  await expect(page.getByTestId("interop-msg")).toContainText("Imported");
  expect(bodiesOf(calls, "interop_import")[0]).toMatchObject({ tool: "codex", name: "ccusage-daily.json" });
  await expect(page.getByTestId("interop-batch")).toContainText("imported from ccusage");

  await page.getByTestId("interop-format").selectOption("tokscale_graph");
  const [download] = await Promise.all([page.waitForEvent("download"), page.getByTestId("interop-export").click()]);
  expect(download.suggestedFilename()).toBe("tokscale-graph.json");
  expect(bodiesOf(calls, "interop_export")[0]).toMatchObject({ exportFormat: "tokscale_graph", all: false });
});

test("imported sessions are marked in the session list", async ({ page }) => {
  const rows = structuredClone(fixtures.sessions.rows);
  rows[0].machine = "@import";
  await mockApi(page, { sessions: { ...fixtures.sessions, rows } });
  await page.goto("/#/sessions");
  await expect(page.getByTestId("session-imported")).toHaveCount(1);
  await expect(page.getByTestId("session-imported")).toHaveText("imported from ccusage/Tokscale");
});
