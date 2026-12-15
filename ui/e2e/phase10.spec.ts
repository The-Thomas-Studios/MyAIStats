import { expect, test } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import { mockApi } from "./mock";

const mcp_status = { available: true, command: "claude mcp add --scope user myaistats -- myaistats-mcp", targets: [] };

test("portable: badge, no autostart, and a warning next to the status line and MCP installers", async ({ page }) => {
  await mockApi(page, { app_info: { ...fixtures.app_info, portable: true }, mcp_status });
  await page.goto("/#/settings");
  await expect(page.getByTestId("portable-badge")).toBeVisible();
  await expect(page.getByRole("switch", { name: "Launch at login" })).toBeDisabled();
  await expect(page.getByTestId("portable-note")).toHaveCount(2);
});

test("installed: no portable badge or warnings", async ({ page }) => {
  await mockApi(page, { mcp_status });
  await page.goto("/#/settings");
  await expect(page.getByRole("switch", { name: "Launch at login" })).toBeEnabled();
  await expect(page.getByTestId("portable-badge")).toHaveCount(0);
  await expect(page.getByTestId("portable-note")).toHaveCount(0);
});
