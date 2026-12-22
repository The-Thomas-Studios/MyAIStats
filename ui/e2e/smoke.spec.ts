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

test("the welcome dialog names the three default network requests", async ({ page }) => {
  await mockApi(page, { settings_get: { ...fixtures.settings_get, onboarded: false } });
  await page.goto("/#/");
  await expect(page.getByRole("dialog")).toContainText("asks Anthropic for your Claude limits and for the totals of your Claude Code cloud sessions");
});

test("onboarding chooses network and login features, then starts the tour", async ({ page }) => {
  const calls = await mockApi(page, { settings_get: { ...fixtures.settings_get, onboarded: false } });
  await page.goto("/#/");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Uses your login");
  await dialog.getByRole("switch", { name: /Ask Anthropic for my Claude limits/ }).click();
  // Turning on a feature that is off by default shows what it reads and sends.
  await dialog.getByRole("switch", { name: /Count my Codex cloud tasks/ }).click();
  await expect(dialog.getByTestId("onboarding-codexCloudTasks")).toContainText("~/.codex/auth.json");
  await page.getByTestId("onboarding-next").click();
  await expect.poll(() => bodiesOf(calls, "settings_set").at(-1)?.settings).toMatchObject({ onboarded: true, claudeOauthLimits: false, codexCloudTasks: true, claudeCloudSessions: true });
  const tour = page.getByTestId("tour");
  await expect(tour).toContainText("Step 1 of 10");
  await tour.getByRole("button", { name: "Next" }).click();
  await expect(tour).toContainText("Step 2 of 10");
  await page.keyboard.press("Escape");
  await expect(tour).toBeHidden();
});

test("the tour can be started again from Settings", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/settings");
  await page.getByTestId("tour-again").click();
  await expect(page.getByTestId("tour")).toContainText("Step 1 of 10");
  await page.getByRole("button", { name: "Skip" }).click();
  await expect(page.getByTestId("tour")).toBeHidden();
});

test("Claude cloud sessions are counted by default; Codex cloud tasks ask for consent", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/settings");
  const claude = page.getByRole("switch", { name: /Count my Claude Code cloud sessions/ });
  await expect(claude).toBeChecked();
  await claude.click();
  await expect.poll(() => bodiesOf(calls, "settings_set").at(-1)?.settings).toMatchObject({ claudeCloudSessions: false });
  const codex = page.getByRole("switch", { name: /Count my Codex cloud tasks/ });
  await expect(codex).not.toBeChecked();
  await codex.click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("chatgpt.com");
  await expect(dialog).toContainText("~/.codex/auth.json");
  await dialog.getByRole("button", { name: "Turn on" }).click();
  await expect.poll(() => bodiesOf(calls, "settings_set").at(-1)?.settings).toMatchObject({ codexCloudTasks: true });
});

test("the Tools page shows cloud sessions and Codex cloud tasks", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/tools");
  const card = page.getByTestId("cloud-card");
  await expect(card.getByTestId("cloud-claude")).toContainText("14");
  await expect(card.getByTestId("cloud-claude")).toContainText("Counted in every total");
  await expect(card.getByTestId("cloud-codex")).toContainText("Turn on “Count my Codex cloud tasks” in Settings to continue.");
  await mockApi(page, {
    cloud_status: {
      claude: { ...fixtures.cloud_status.claude, error: "login expired", errorKind: "expired" },
      codex: { enabled: true, total: 38, last7: 9, last30: 30, failed: 4, okAt: Date.now() - 60_000, error: null, errorKind: null },
    },
  });
  await page.reload();
  await expect(card.getByTestId("cloud-error-claude")).toContainText("Open the Claude app (it renews its own login) or run claude /login in a terminal");
  await expect(card.getByTestId("cloud-codex")).toContainText("38");
  await expect(card.getByTestId("cloud-codex")).toContainText("4 failed.");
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
  await expect(page.getByText(/Runs out at this pace|Will not hit 100% before the reset/).first()).toBeVisible();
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
