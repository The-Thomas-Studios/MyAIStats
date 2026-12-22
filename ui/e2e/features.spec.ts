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
  await page.getByRole("radio", { name: "Tags" }).click();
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

test("an installed helper without limits explains where Claude limits come from", async ({ page }) => {
  const limits = fixtures.limits.filter((w) => w.tool !== "claude_code");
  const helpers = fixtures.statusline_status.helpers.map((h) => (h.tool === "claude" ? { ...h, exists: true, installed: true } : h));
  await mockApi(page, {
    limits,
    claude_limits_status: { recentUsage: true, statusline: false, network: true, source: "none" },
    statusline_status: { ...fixtures.statusline_status, helpers },
    claude_limits_error: "login expired",
    resets: { ...fixtures.resets, fallbackReason: "expired" },
  });
  await page.goto("/#/limits");
  const card = page.getByTestId("claude-helper-required");
  await expect(card).toContainText("Waiting for Claude Code limits");
  await expect(page.getByTestId("claude-helper-text")).toContainText("Cloud sessions");
  // Nothing came from the status line either, so the banner does not claim it did.
  const fb = page.getByTestId("limits-fallback");
  await expect(fb).toContainText("Anthropic did not return Claude limits");
  await expect(fb).not.toContainText("come from the status line");
  await expect(fb).toContainText("claude /login");
});

test("limits show the source, saved resets, extra usage and the bonus from resets", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/limits");
  await expect(page.getByTestId("limit-source")).toHaveText("From Anthropic");
  const saved = page.getByTestId("saved-resets");
  await expect(saved.getByTestId("saved-reset")).toHaveCount(2);
  await expect(saved).toContainText("2 saved");
  await expect(page.getByTestId("saved-line")).toContainText("2 saved resets");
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
    claude_limits_status: { ...fixtures.claude_limits_status, source: "statusline" },
    resets: {
      ...fixtures.resets,
      fallbackReason: "expired",
      spendHints: [{ tool: "claude_code", window: "weekly", usedPercent: 91, resetsIn: 3 * 86_400_000 }],
    },
  });
  await page.goto("/#/limits");
  const fb = page.getByTestId("limits-fallback");
  await expect(fb).toContainText("Claude limits come from the status line");
  await expect(fb).toContainText("login on this computer has expired");
  // The raw error repeats a reason that is already explained.
  await expect(fb).not.toContainText("HTTP 401");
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

test("the agents page shows spend by action, loops, heavy files, errors, speed and cost per line", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/agents");
  await expect(page.getByRole("heading", { name: "Agents", level: 1 })).toBeVisible();
  await expect(page.getByTestId("action-row")).toHaveCount(fixtures.agent_actions.length);
  await expect(page.getByTestId("action-row").first()).toContainText("Read");
  await expect(page.getByTestId("loop-row").first()).toContainText(fixtures.agent_loops[0].name);
  await expect(page.getByTestId("loop-row").first()).toContainText("same call");
  await expect(page.getByTestId("file-row").first()).toContainText(fixtures.heavy_files[0].path.split("/").pop()!);
  await expect(page.getByTestId("error-tool")).toHaveCount(fixtures.api_errors.tools.length);
  await expect(page.getByTestId("speed-row")).toHaveCount(fixtures.model_speed.length);
  await expect(page.getByTestId("speed-row").first()).toContainText("tok/s");
  await expect(page.getByTestId("line-cost-row").first()).toContainText("/ 1K lines");
  await expect(page.getByText("Cheapest")).toHaveCount(1);
  for (const cmd of ["agent_actions", "agent_loops", "heavy_files", "api_errors", "model_speed", "line_cost"]) {
    expect(bodiesOf(calls, cmd)[0]).toHaveProperty("filters");
  }
});

test("limits tell which plan is cheaper for the last 30 days", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/limits");
  const cards = page.getByTestId("plan-advice");
  await expect(cards).toHaveCount(fixtures.plan_advice.length);
  const claude = fixtures.plan_advice[0];
  await expect(cards.first()).toContainText(`now: ${claude.currentPlan}`);
  await expect(cards.first()).toContainText("Best");
  await expect(cards.first()).toContainText("API");
});

test("a session is priced on other models from its drawer", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/sessions");
  await page.getByTestId("session-row").first().click();
  await page.getByRole("radio", { name: "Other models" }).click();
  const list = page.getByTestId("session-models");
  await expect(list).toBeVisible();
  await expect(page.getByTestId("session-model-row")).toHaveCount(Math.min(15, fixtures.session_what_if.alternatives.length));
  await expect(list).toContainText("less on");
  const body = bodiesOf(calls, "session_what_if")[0];
  expect(body.sessionId).toBe(fixtures.sessions.rows[0].sessionId);
  await page.getByTestId("session-models-provider").selectOption("google");
  const google = fixtures.session_what_if.alternatives.filter((a) => a.provider === "google").length;
  await expect(page.getByTestId("session-model-row")).toHaveCount(google);
});

test("the time page charts active hours per day", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/time");
  await expect(page.getByText("Active hours")).toBeVisible();
  const hours = Math.round(fixtures.active_hours.totalMs / 3_600_000);
  await expect(page.getByTestId("active-total")).toHaveText(`${hours.toLocaleString("en-US")} h`);
  expect(bodiesOf(calls, "active_hours")[0]).toHaveProperty("filters");
});

test("palette search finds session notes and projects by path", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/");
  await expect(page.getByTestId("palette-open")).toBeVisible();
  await page.keyboard.press("Control+k");
  await page.getByTestId("palette-input").fill("router");
  const note = page.locator('[data-testid="palette-item"][data-kind="note"]');
  await expect(note).toContainText("Big refactor of the request router");
  await expect(page.locator('[data-testid="palette-item"][data-kind="project"]').filter({ hasText: "lsp-kit" })).toBeVisible();
  await expect.poll(() => bodiesOf(calls, "search").some((b) => b.text === "router")).toBe(true);
  await note.click();
  await expect(page).toHaveURL(/#\/sessions/);
  await expect(page.getByRole("dialog")).toBeVisible();
  expect(bodiesOf(calls, "session_detail").at(-1)).toMatchObject({ source: "cursor" });
});

test("settings: session summary switch and the update check needs consent", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/settings");
  await expect(page.getByRole("switch", { name: /Session summary/ })).toBeChecked();
  await expect(page.getByTestId("update-check")).toBeDisabled();
  const before = calls.filter((c) => c === "settings_set").length;
  await page.getByRole("switch", { name: /Check for new versions/ }).click();
  await expect(page.getByRole("dialog")).toContainText("api.github.com");
  expect(calls.filter((c) => c === "settings_set").length).toBe(before);
});

test("a newer release shows a banner that opens the release page", async ({ page }) => {
  const status = { ...fixtures.update_status, enabled: true, latest: "9.9.0", newer: true };
  await mockApi(page, { update_status: status, settings_get: { ...fixtures.settings_get, updateCheck: true } });
  await page.goto("/#/settings");
  await expect(page.getByTestId("update-banner")).toContainText("9.9.0");
  await expect(page.getByTestId("update-row")).toContainText("Version 9.9.0 is available");
  await expect(page.getByTestId("update-check")).toBeEnabled();
});

test("a reset held until a limit is hit counts as saved, and a missing answer is explained", async ({ page }) => {
  const resets = structuredClone(fixtures.resets) as unknown as { banked: Record<string, unknown> };
  const held = { label: "Weekly reset", resetsTotal: 1, resetsLeft: 1, startsAt: null, endsAt: null, clears: ["weekly"], paused: false, usableNow: false, unavailableReason: "needs_limit" };
  resets.banked = { ...resets.banked, available: 0, saved: 1, grants: [{ grant: held, available: false }] };
  await mockApi(page, { resets });
  await page.goto("/#/limits");
  await expect(page.getByTestId("saved-line")).toContainText("1 saved reset");
  await expect(page.getByTestId("saved-reset")).toContainText("Usable once you hit a limit");
  await expect(page.getByTestId("limit-card").first()).not.toContainText("Will not hit 100%");
  await mockApi(page, { resets: { ...resets, banked: { ...resets.banked, eligible: false, ineligibleReason: "surface", available: 0, saved: 0, grants: [] } } });
  await page.reload();
  await expect(page.getByTestId("saved-ineligible")).toContainText("claude.ai");
  await expect(page.getByTestId("saved-line")).toHaveCount(0);
});

test("the cloud card says what Anthropic listed when nothing is counted", async ({ page }) => {
  const claude = { ...fixtures.cloud_status.claude, sessions: 0, cost: 0, okAt: Date.now() - 60_000 };
  await mockApi(page, { cloud_status: { ...fixtures.cloud_status, claude: { ...claude, listed: 0 } } });
  await page.goto("/#/tools");
  const none = page.getByTestId("cloud-claude-none");
  await expect(none).toContainText("lists no cloud sessions");
  await mockApi(page, { cloud_status: { ...fixtures.cloud_status, claude: { ...claude, listed: 3 } } });
  await page.reload();
  await expect(none).toContainText("3 cloud sessions, but without usage numbers");
  await mockApi(page, { cloud_status: { ...fixtures.cloud_status, claude: { ...claude, listed: null, error: "HTTP 500", errorKind: "http" } } });
  await page.reload();
  await expect(page.getByTestId("cloud-error-claude")).toContainText("HTTP 500");
});
