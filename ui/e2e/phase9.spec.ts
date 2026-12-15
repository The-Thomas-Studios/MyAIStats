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
