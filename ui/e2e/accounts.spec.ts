import { expect, test } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import { bodiesOf, mockApi } from "./mock";

const work = fixtures.accounts.find((a) => a.name === "Work")!;

test("settings list the accounts found and rename one", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/settings");
  const card = page.getByTestId("accounts");
  await expect(card.getByTestId("account-row")).toHaveCount(fixtures.accounts.length);
  await expect(card.getByTestId("account-row").first()).toContainText(fixtures.accounts[0].email!);
  await expect(card.getByTestId("account-row").first()).toContainText("signed in");
  const name = card.getByTestId("account-name").first();
  await name.fill("Personal");
  await name.press("Enter");
  await expect.poll(() => bodiesOf(calls, "account_rename")[0]).toEqual({ id: fixtures.accounts[0].id, name: "Personal" });
});

test("the account filter narrows every dashboard", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/");
  await page.getByTestId("account-filter").click();
  await expect(page.getByTestId("account-option")).toHaveCount(fixtures.accounts.length);
  await page.getByTestId("account-option").filter({ hasText: "Work" }).click();
  await expect
    .poll(() => bodiesOf(calls, "overview").some((b) => JSON.stringify((b.filters as { accounts?: number[] })?.accounts) === `[${work.id}]`))
    .toBe(true);
  await page.keyboard.press("Escape");
  // A chip names the account and removes it.
  await page.getByRole("button", { name: "Work" }).click();
  await expect(page.getByTestId("account-filter")).not.toContainText("1");
});

test("limits show the accounts not signed in now with their last values", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/limits");
  const other = page.getByTestId("limit-card-other");
  await expect(other).toHaveCount(1);
  await expect(other).toContainText("Work");
  await expect(other).toContainText("not signed in now");
  await expect(other.getByTestId("limit-window")).toHaveCount(fixtures.limits_accounts.length);
});

test("the session drawer names the session's account", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/sessions");
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("session-account")).toContainText("Work");
});
