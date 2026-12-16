import { expect, test } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import { bodiesOf, mockApi } from "./mock";

const routes = [
  { path: "", title: "Overview" },
  { path: "tokens", title: "Tokens & cost" },
  { path: "tools", title: "Tools & models" },
  { path: "savings", title: "Savings" },
  { path: "time", title: "Time" },
  { path: "projects", title: "Projects" },
  { path: "sessions", title: "Sessions" },
  { path: "limits", title: "Limits & budgets" },
  { path: "wrapped", title: "Wrapped" },
  { path: "achievements", title: "Achievements" },
  { path: "sources", title: "Sources" },
  { path: "settings", title: "Settings" },
];

for (const r of routes) {
  test(`${r.title} renders without errors`, async ({ page }) => {
    const errors: string[] = [];
    page.on("pageerror", (e) => errors.push(String(e)));
    page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
    await mockApi(page);
    await page.goto(`/#/${r.path}`);
    await expect(page.getByRole("heading", { level: 1, name: r.title })).toBeVisible();
    await page.waitForLoadState("networkidle");
    expect(errors).toEqual([]);
  });
}

test("charts draw on the overview", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/");
  await expect(page.locator("canvas").first()).toBeVisible();
});

test("switching the language to Russian updates the UI", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/settings");
  await page.getByRole("combobox", { name: "Language" }).selectOption("ru");
  await expect(page.getByRole("heading", { level: 1, name: "Настройки" })).toBeVisible();
});

test("German and Spanish are available", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/settings");
  await page.getByRole("combobox", { name: "Language" }).selectOption("de");
  await expect(page.getByRole("heading", { level: 1, name: "Einstellungen" })).toBeVisible();
  await page.getByRole("combobox", { name: "Sprache" }).selectOption("es");
  await expect(page.getByRole("heading", { level: 1, name: "Ajustes" })).toBeVisible();
});

test("first launch shows the welcome dialog", async ({ page }) => {
  await mockApi(page, { settings_get: { ...fixtures.settings_get, onboarded: false } });
  await page.goto("/#/");
  await expect(page.getByRole("dialog")).toBeVisible();
});

test("network opt-ins ask for consent before turning on", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/settings");
  const before = calls.filter((c) => c === "settings_set").length;
  await page.getByRole("switch", { name: /Read Antigravity quota/ }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  expect(calls.filter((c) => c === "settings_set").length).toBe(before);
});

test("the Claude limits request is on by default, turns off at once and asks again to turn on", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/settings");
  const claude = page.getByRole("switch", { name: /Ask Anthropic for my Claude limits/ });
  await expect(claude).toBeChecked();
  await claude.click();
  await expect.poll(() => bodiesOf(calls, "settings_set").at(-1)?.settings).toMatchObject({ claudeOauthLimits: false });
  await expect(claude).not.toBeChecked();
  await claude.click();
  await expect(page.getByRole("dialog")).toContainText("api.anthropic.com");
});

test("the welcome dialog names both default network requests", async ({ page }) => {
  await mockApi(page, { settings_get: { ...fixtures.settings_get, onboarded: false } });
  await page.goto("/#/");
  await expect(page.getByRole("dialog")).toContainText("Two network requests");
  await expect(page.getByRole("dialog")).toContainText("asks Anthropic for your Claude limits");
});

test("overview shows the unusual-spend banner and the month forecast", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/");
  await expect(page.getByRole("status").filter({ hasText: "Unusual spend" })).toContainText("one Claude Code session in atlas-api");
  await expect(page.getByText("Month forecast")).toBeVisible();
  await page.getByRole("button", { name: "Expected" }).first().click();
  await expect.poll(() => calls.includes("anomaly_dismiss")).toBe(true);
});

test("limits show the pace towards 100%", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/limits");
  await expect(page.getByText(/At this pace 100% at|Will not hit 100% before the reset/).first()).toBeVisible();
});

test("the session drawer flags a bloated context", async ({ page }) => {
  const report = {
    source: "claude_code",
    sessionId: "demo-spike-session",
    model: "claude-opus-4-1",
    window: 200000,
    peakPct: 93,
    flagged: true,
    reason: "context",
    growth: null,
    advice: "compact",
    flaggedAt: 1,
    points: [
      { ts: 1_765_000_000_000, prompt: 20000, pct: 10, cost: 0.3 },
      { ts: 1_765_000_600_000, prompt: 186000, pct: 93, cost: 2.8 },
    ],
  };
  await mockApi(page, { session_context: report, session_detail: null });
  await page.goto("/#/sessions");
  await page.getByTestId("session-row").filter({ hasText: "atlas-api" }).first().click();
  await expect(page.getByText("The prompt reached 93% of the context window. Run /compact.")).toBeVisible();
});

test("installing the status line shows the diff first", async ({ page }) => {
  const plan = {
    tool: "claude",
    path: "/home/demo/.claude/settings.json",
    exists: true,
    before: "{}",
    after: "{}",
    diff: ["  {", '+   "statusLine": {', '+     "type": "command"', "+   }", "  }"],
    previousCommand: "my-old-statusline",
    alreadyInstalled: false,
  };
  const calls = await mockApi(page, { statusline_plan: plan });
  await page.goto("/#/settings");
  await page.getByRole("button", { name: "Install" }).first().click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText('"statusLine": {');
  await expect(dialog).toContainText("my-old-statusline");
  expect(calls).not.toContain("statusline_install");
  await dialog.getByRole("button", { name: "Install" }).click();
  await expect.poll(() => calls.includes("statusline_install")).toBe(true);
});
