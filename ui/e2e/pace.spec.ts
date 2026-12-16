import { expect, test } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import { bodiesOf, mockApi } from "./mock";

test("the time page shows who waits for whom, by day and by project", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/time");
  const card = page.getByTestId("waiting");
  await expect(card).toContainText("Who waits for whom");
  expect(bodiesOf(calls, "waiting")[0]).toHaveProperty("filters");
  await expect(card.getByTestId("wait-project")).toHaveCount(fixtures.waiting.projects.length);
  await expect(card.getByTestId("wait-project").first()).toContainText(fixtures.waiting.projects[0].project);
  // Tools without prompt times are named, not drawn as zeros.
  await expect(card.getByTestId("pace-silent")).toContainText("does not write");
});

test("model speed by day marks slow days and switches model and metric", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/agents");
  const card = page.getByTestId("speed-days");
  const first = fixtures.speed_days[0];
  const slow = first.days.filter((d) => d.slow).length;
  await expect(card).toContainText(`${slow} slow day`);
  await expect(card.getByTestId("slow-days")).toBeVisible();
  await card.getByRole("radio", { name: "tok/s" }).click();
  await expect(card.getByRole("radio", { name: "tok/s" })).toHaveAttribute("aria-checked", "true");
  const other = fixtures.speed_days[1];
  await card.getByTestId("speed-model").selectOption(`${other.source}|${other.model}`);
  await expect(card).toContainText(`${other.days.filter((d) => d.slow).length} slow day`);
});

test("the limits page suggests the best hours to start heavy work", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/limits");
  const card = page.getByTestId("best-start");
  await expect(card.getByTestId("start-pick")).toHaveCount(fixtures.best_start.picks.length);
  await expect(card.getByTestId("start-pick").first()).toContainText(`${Math.round(fixtures.best_start.picks[0].score)} / 100`);
  await expect(card.getByTestId("start-pick").first()).toContainText("fresh window");
});

test("settings set how early the limit forecast warns", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/settings");
  await expect(page.getByTestId("eta-5h")).toHaveValue("30");
  await expect(page.getByTestId("eta-weekly")).toHaveValue("12");
  await page.getByTestId("eta-5h").selectOption("60");
  await expect.poll(() => bodiesOf(calls, "settings_set").some((b) => (b.settings as { etaLead5hMinutes?: number }).etaLead5hMinutes === 60)).toBe(true);
  await page.getByTestId("eta-weekly").selectOption("0");
  await expect.poll(() => bodiesOf(calls, "settings_set").some((b) => (b.settings as { etaLeadWeeklyHours?: number }).etaLeadWeeklyHours === 0)).toBe(true);
});
