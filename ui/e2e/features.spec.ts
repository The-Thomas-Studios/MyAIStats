import { expect, test } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import { bodiesOf, mockApi } from "./mock";

test("bulk tagging sends the selected sessions", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/sessions");
  const rows = page.getByTestId("session-row");
  await rows.nth(0).getByRole("checkbox").click();
  await rows.nth(2).getByRole("checkbox").click();
  const bar = page.getByTestId("bulk-bar");
  await expect(bar).toContainText("2 sessions selected");
  await bar.getByRole("button", { name: "Tag" }).click();
  await page.getByRole("button", { name: /^Bug/ }).click();
  await expect.poll(() => bodiesOf(calls, "tag_sessions").length).toBe(1);
  const body = bodiesOf(calls, "tag_sessions")[0] as { keys: { sessionId: string }[]; add: number[] };
  const ids = fixtures.sessions.rows.map((r) => r.sessionId);
  expect(body.keys.map((k) => k.sessionId)).toEqual([ids[0], ids[2]]);
  expect(body.add).toEqual([1]);
});

test("search filters pass cost and active-time ranges", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/sessions");
  await page.getByRole("button", { name: "Search filters" }).click();
  await page.getByRole("textbox", { name: "Minimum cost" }).fill("1.5");
  await page.getByRole("textbox", { name: "Maximum active time" }).fill("90");
  await expect
    .poll(() => bodiesOf(calls, "sessions").some((b) => {
      const q = b.query as { minCost?: number; maxDurationMs?: number };
      return q.minCost === 1.5 && q.maxDurationMs === 90 * 60_000;
    }))
    .toBe(true);
});

test("the session drawer has requests, per-minute spend and commits", async ({ page }) => {
  const commits = fixtures.code_stats.recent.slice(0, 2);
  await mockApi(page, { session_commits: commits });
  await page.goto("/#/sessions");
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("minute-chart")).toBeVisible();
  await page.getByRole("radio", { name: "Requests" }).click();
  await expect(page.getByTestId("request-row").first()).toBeVisible();
  await page.getByRole("radio", { name: "Code" }).click();
  await expect(page.getByTestId("commit-row")).toHaveCount(2);
  await expect(page.getByTestId("commit-row").first()).toContainText(commits[0].hash.slice(0, 8));
});

test("a session note is saved", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/sessions");
  await page.getByTestId("session-row").first().click();
  await page.getByRole("textbox", { name: "Note" }).fill("try the new parser");
  await expect.poll(() => bodiesOf(calls, "note_set").at(-1)?.note).toBe("try the new parser");
  await expect(page.getByText("Saved", { exact: true })).toBeVisible();
});

test("projects show the code view", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/projects");
  await page.getByRole("radio", { name: "Code" }).click();
  await expect(page.getByText("Cost per commit", { exact: true })).toBeVisible();
  await expect(page.getByTestId("feature-row").first()).toBeVisible();
  await expect(page.getByTestId("commit-row").first()).toBeVisible();
});

test("savings page lists recommendations with an estimate label", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/savings");
  await expect(page.getByTestId("recommendation").first()).toBeVisible();
  await expect(page.getByText("Estimate, quality not taken into account").first()).toBeVisible();
});

test("overview shows the savings and year-over-year cards", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/");
  await expect(page.getByTestId("savings-card")).toBeVisible();
  await expect(page.getByTestId("yoy-card")).toBeVisible();
});

test("the year-over-year card says when last year has no data", async ({ page }) => {
  await mockApi(page, { compare: { ...fixtures.compare, previousEmpty: true } });
  await page.goto("/#/");
  await expect(page.getByTestId("yoy-card")).toContainText("No usage recorded in");
});

test("compare mode shows both periods side by side", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/");
  await page.getByRole("button", { name: "Compare" }).click();
  await page.getByRole("button", { name: "Previous period" }).click();
  await expect(page.getByTestId("compare-strip")).toBeVisible();
  await expect(page.getByTestId("compare-strip")).toContainText("Cost per active day");
  expect(bodiesOf(calls, "compare").some((b) => b.compareMode === "previous")).toBe(true);
});

test("a tag filter reaches every dashboard query", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/");
  await page.getByRole("button", { name: "Tags", exact: true }).click();
  await page.getByRole("button", { name: /^Feature/ }).click();
  await expect
    .poll(() => bodiesOf(calls, "overview").some((b) => JSON.stringify((b.filters as { tags?: number[] })?.tags) === "[2]"))
    .toBe(true);
});

test("tools show work types by tag", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/tools");
  await expect(page.getByTestId("work-types")).toContainText("Untagged");
});

test("settings manage tags, git link and savings thresholds", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/settings");
  await expect(page.locator("#tags")).toContainText("Auto-tag rules");
  await page.getByRole("switch", { name: "Hide commit messages" }).click();
  await expect.poll(() => bodiesOf(calls, "settings_set").some((b) => (b.settings as { gitHideSubjects?: boolean }).gitHideSubjects === true)).toBe(true);
  await page.getByRole("button", { name: "Sync now" }).click();
  await expect.poll(() => calls.includes("git_sync")).toBe(true);
});

test("what if picks a target from the catalog and can replace one model", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/tokens");
  await page.getByTestId("whatif-target").click();
  await page.getByPlaceholder("Search models…").fill("gemini-2.5-f");
  await page.getByRole("option", { name: /gemini-2\.5-flash/ }).first().click();
  await expect.poll(() => bodiesOf(calls, "what_if").some((b) => b.target === "gemini-2.5-flash" && !b.fromModel)).toBe(true);
  await page.getByRole("radio", { name: "Replace one model" }).click();
  await page.getByTestId("whatif-from").click();
  await page.getByRole("option", { name: /gpt-5-codex/ }).first().click();
  await expect
    .poll(() => bodiesOf(calls, "what_if").some((b) => b.target === "gemini-2.5-flash" && b.fromModel === "gpt-5-codex"))
    .toBe(true);
});

test("clicking a project card filters the dashboard but keeps every card listed", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/projects");
  const cards = page.getByTestId("project-card");
  await expect(cards.first()).toBeVisible();
  const count = await cards.count();
  await cards.first().click();
  await expect(cards.first()).toHaveAttribute("aria-pressed", "true");
  await expect(cards).toHaveCount(count);
  await expect(page.getByText("1 project in the filter")).toBeVisible();
  const projectsCalls = bodiesOf(calls, "projects");
  expect((projectsCalls.at(-1)?.filters as { projects: string[] }).projects).toEqual([]);
  await page.getByText("1 project in the filter").click();
  await expect(cards.first()).toHaveAttribute("aria-pressed", "false");
});

test("overview blocks open a detail drawer", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/");
  await page.getByText("This month", { exact: true }).click();
  const drawer = page.getByRole("dialog");
  await expect(drawer.getByText("By tool")).toBeVisible();
  await expect(drawer.getByText("Token types")).toBeVisible();
  const month = fixtures.overview.month;
  await expect
    .poll(() => bodiesOf(calls, "breakdown").some((b) => (b.filters as { fromDay: number }).fromDay === month.fromDay && b.dimension === "model"))
    .toBe(true);
  await page.keyboard.press("Escape");
  await page.getByText("Priciest session").click();
  await expect(page.getByRole("dialog").getByText("Context window")).toBeVisible();
});

test("limits require the status-line helper when Claude Code is used without limits", async ({ page }) => {
  const limits = fixtures.limits.filter((w) => w.tool !== "claude_code");
  await mockApi(page, { limits, claude_limits_status: { recentUsage: true, statusline: false, network: false } });
  await page.goto("/#/limits");
  const card = page.getByTestId("claude-helper-required");
  await expect(card).toBeVisible();
  await expect(card.getByRole("button", { name: "Install" })).toBeVisible();
  await expect(page.getByTestId("limit-card")).toHaveCount(1);
  await expect(page.getByText("estimate", { exact: false })).toHaveCount(0);
});

test("limits show the source, saved resets, extra usage and the bonus from resets", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/limits");
  await expect(page.getByTestId("limit-source")).toHaveText("From Anthropic");
  const saved = page.getByTestId("saved-resets");
  await expect(saved.getByTestId("saved-reset")).toHaveCount(2);
  await expect(saved).toContainText("2 available");
  await expect(saved).toContainText("1 of 2 left");
  await expect(page.getByTestId("extra-usage")).toContainText("$18.40");
  await expect(page.getByTestId("reset-bonus").getByTestId("bonus-period")).toHaveCount(3);
  await expect(page.getByTestId("reset-bonus")).toContainText("1 saved");
});

test("limits say why they come from the status line, hint to spend a saved reset and to use the rest of a window", async ({ page }) => {
  const forecast = structuredClone(fixtures.forecast) as typeof fixtures.forecast & { limits: Record<string, unknown>[] };
  forecast.limits = forecast.limits.map((l) => (l.tool === "claude_code" && l.window === "5h" ? { ...l, useNow: true } : { ...l, useNow: false }));
  await mockApi(page, {
    forecast,
    claude_limits_error: "HTTP 401",
    resets: {
      ...fixtures.resets,
      fallbackReason: "expired",
      spendHints: [{ tool: "claude_code", window: "weekly", usedPercent: 91, resetsIn: 3 * 86_400_000 }],
    },
  });
  await page.goto("/#/limits");
  const fb = page.getByTestId("limits-fallback");
  await expect(fb).toContainText("Claude limits come from the status line");
  await expect(fb).toContainText("login expired");
  await expect(fb).toContainText("HTTP 401");
  const hint = page.getByTestId("spend-hint");
  await expect(hint).toContainText("91%");
  await expect(hint).toContainText("2 saved resets available");
  await expect(page.getByTestId("use-now")).toContainText("start a heavy task now");
  await expect(page.getByTestId("use-now")).toHaveCount(1);
});

test("reset timeline filters by type; unused limits, the limit heatmap and the subscription bonus are shown", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/limits");
  const tl = page.getByTestId("reset-timeline");
  await expect(tl.getByTestId("reset-row")).toHaveCount(fixtures.reset_timeline.length);
  await expect(tl).toContainText("Unscheduled");
  await tl.getByRole("radio", { name: "Saved" }).click();
  await expect.poll(() => bodiesOf(calls, "reset_timeline").some((b) => b.kind === "banked")).toBe(true);
  await expect(page.getByTestId("unused-limits").getByTestId("unused-row").first()).toContainText("left");
  await expect(page.getByText("Limit use by hour")).toBeVisible();
  expect(bodiesOf(calls, "limit_heatmap")[0]).toMatchObject({ tool: "claude_code", window: "5h" });
  await expect(page.getByTestId("extra-forecast")).toContainText("by the end of the month");
  await expect(page.getByTestId("sub-bonus")).toContainText("+$91.11 returned by early resets");
});

test("settings have the saved-reset hint threshold and limit exports", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/settings");
  await expect(page.getByTestId("reset-hint-pct")).toHaveValue("85");
  await page.getByTestId("reset-hint-pct").fill("90");
  await expect(page.getByText("90%").first()).toBeVisible();
  const ds = page.getByTestId("export-dataset");
  await expect(ds.locator("option[value=limit_windows]")).toHaveText("Limit window history");
  await expect(ds.locator("option[value=resets]")).toHaveText("Resets");
});
