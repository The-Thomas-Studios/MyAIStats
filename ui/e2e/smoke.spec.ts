import { expect, test } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import { mockApi } from "./mock";

const routes = [
  { path: "", title: "Overview" },
  { path: "tokens", title: "Tokens & cost" },
  { path: "tools", title: "Tools & models" },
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
  await page.getByRole("radio", { name: "Русский" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Настройки" })).toBeVisible();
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
  await page.getByRole("switch", { name: /Sync Cursor usage/ }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  expect(calls.filter((c) => c === "settings_set").length).toBe(before);
});
