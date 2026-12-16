import { expect, test } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import { bodiesOf, mockApi } from "./mock";

test("the code view shows survival, cost by folder, languages and the stack", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/projects");
  await page.getByRole("radio", { name: "Code" }).click();

  const survival = page.getByTestId("survival");
  await expect(survival.getByTestId("survival-total")).toHaveCount(3);
  const week = fixtures.survival.total[0];
  await expect(survival.getByTestId("survival-total").first()).toContainText(`${Math.round(week.rate! * 100)}`);
  // A horizon the commits have not reached yet says so instead of showing 0 %.
  await expect(survival.getByTestId("survival-total").nth(2)).toContainText("Not 90 days old yet");
  await expect(survival.getByTestId("survival-row")).toHaveCount(Math.min(8, fixtures.survival.projects.length));
  await survival.getByTestId("survival-by").selectOption("tools");
  await expect(survival.getByTestId("survival-row")).toHaveCount(Math.min(8, fixtures.survival.tools.length));
  await expect(survival).toContainText("were not on the main branch");

  const folders = page.getByTestId("folders");
  await expect(folders.locator("canvas")).toBeVisible();
  await expect(folders.getByTestId("code-silent")).toContainText("does not write");
  await folders.getByRole("button", { name: "Show as table" }).click();
  await expect(folders.locator("tbody tr").first()).toContainText(fixtures.folder_costs.projects[0].name);

  const languages = page.getByTestId("languages");
  await expect(languages.getByTestId("language-row")).toHaveCount(fixtures.languages.rows.length);
  await expect(languages.getByTestId("language-row").first()).toContainText(fixtures.languages.rows[0].language);
  const stacks = page.getByTestId("stacks");
  await expect(stacks.getByTestId("stack-project").first()).toContainText(fixtures.languages.projects[0].stack[0]);
  expect(bodiesOf(calls, "languages")[0]).toHaveProperty("filters");
});

test("work types group spend by type and tell how each type was decided", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/tools");
  const card = page.getByTestId("work-types");
  await expect(card.getByTestId("work-kind-row")).toHaveCount(6);
  await expect(card.getByTestId("work-kind-row").first()).toContainText("Feature");
  const signals = Object.fromEntries(fixtures.work_kinds.signals);
  await expect(card.getByTestId("work-signals")).toContainText(`by branch: ${signals.branch}`);
  expect(bodiesOf(calls, "work_kinds")[0]).toMatchObject({ granularity: "month" });
  // Switching to tags shows the tag table instead.
  await page.getByRole("radio", { name: "Tags" }).click();
  await expect(card.getByTestId("work-kind-row")).toHaveCount(0);
});

test("the session panel corrects the work type by hand", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/sessions");
  await page.getByTestId("session-row").first().click();
  const work = page.getByTestId("session-work");
  await expect(work).toContainText("from the branch name");
  await work.getByTestId("session-work-select").selectOption("bug");
  await expect.poll(() => bodiesOf(calls, "session_work_set").length).toBe(1);
  const row = fixtures.sessions.rows[0];
  expect(bodiesOf(calls, "session_work_set")[0]).toMatchObject({ source: row.source, sessionId: row.sessionId, kind: "bug" });
});
