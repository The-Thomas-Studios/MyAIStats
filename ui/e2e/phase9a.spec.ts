import { expect, test } from "@playwright/test";
import { bodiesOf, mockApi } from "./mock";

const target = { path: "/home/demo/.claude.json", exists: true, installed: false, hasBackup: false, command: null };
const plan = {
  path: target.path,
  exists: true,
  diff: ['  "mcpServers": {', '    "other": {', "      ...", "-   }", "+   },", '+   "myaistats": {', '+     "type": "stdio",'],
  alreadyInstalled: false,
  replacesOther: false,
};

test("MCP: the add command is shown and Install previews the change before writing", async ({ page }) => {
  const calls = await mockApi(page, {
    mcp_status: {
      available: true,
      command: "claude mcp add --scope user myaistats -- '/opt/myaistats/myaistats-mcp' --db '/home/demo/myaistats.db'",
      targets: [target],
    },
    mcp_plan: plan,
    mcp_install: null,
  });
  await page.goto("/#/settings");
  await expect(page.getByTestId("mcp-command")).toContainText("claude mcp add --scope user myaistats --");
  await page.getByTestId("mcp-install").click();
  await expect(page.getByTestId("mcp-diff")).toContainText('+   "myaistats": {');
  expect(calls).not.toContain("mcp_install");
  expect(bodiesOf(calls, "mcp_plan")[0]).toMatchObject({ path: target.path });
  await page.getByTestId("mcp-confirm").click();
  await expect(page.getByTestId("mcp-msg")).toContainText("Added");
  expect(bodiesOf(calls, "mcp_install")[0]).toMatchObject({ mcpPlan: plan });
});

test("MCP: an installed entry can be removed; without the binary only the command shows", async ({ page }) => {
  const calls = await mockApi(page, {
    mcp_status: { available: true, command: "claude mcp add", targets: [{ ...target, installed: true, hasBackup: true, command: "/opt/myaistats/myaistats-mcp" }] },
    mcp_uninstall: "restored",
  });
  await page.goto("/#/settings");
  await page.getByTestId("mcp-uninstall").click();
  await expect(page.getByTestId("mcp-msg")).toContainText("Restored the original file");
  expect(bodiesOf(calls, "mcp_uninstall")[0]).toMatchObject({ path: target.path });

  await mockApi(page, { mcp_status: { available: false, command: "claude mcp add --scope user myaistats -- myaistats-mcp", targets: [target] } });
  await page.reload();
  await expect(page.getByTestId("mcp-command")).toBeVisible();
  await expect(page.getByTestId("mcp-install")).toHaveCount(0);
});
