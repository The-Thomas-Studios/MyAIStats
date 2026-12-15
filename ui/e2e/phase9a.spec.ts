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

const plugin = {
  id: "jsonl-usage",
  source: "plugin:jsonl-usage",
  name: "JSONL usage",
  version: "0.1.0",
  globs: ["**/*.jsonl"],
  folders: ["/home/demo/logs"],
  enabled: false,
  error: null,
  sha256: "ab".repeat(32),
  files: 0,
  events: 0,
  tokens: 0,
};

test("plugins: add a .wasm, enabling needs the third-party warning", async ({ page }) => {
  const calls = await mockApi(page, {
    plugins: [plugin],
    plugin_add: { id: plugin.id, name: plugin.name, version: plugin.version },
    plugin_set_enabled: null,
  });
  await page.goto("/#/sources");
  await page.getByTestId("plugin-file").setInputFiles({ name: "plugin.wasm", mimeType: "application/wasm", buffer: Buffer.from([0, 97, 115, 109]) });
  await expect(page.getByTestId("plugin-msg")).toContainText("Added JSONL usage 0.1.0");
  expect(bodiesOf(calls, "plugin_add")[0]).toMatchObject({ wasmBase64: "AGFzbQ==" });
  await expect(page.getByTestId("plugin-row")).toContainText("third-party");
  await page.getByTestId("plugin-toggle").getByRole("switch").click();
  await expect(page.getByRole("dialog")).toContainText("third-party code");
  expect(calls).not.toContain("plugin_set_enabled");
  await page.getByTestId("plugin-confirm").click();
  await expect.poll(() => bodiesOf(calls, "plugin_set_enabled")[0]).toMatchObject({ plugin: plugin.id, enabled: true });
});

test("plugins: a disabled plugin shows why, and the list can be empty", async ({ page }) => {
  await mockApi(page, { plugins: [{ ...plugin, error: "stopped: it used up its instruction budget (endless loop?) (file a.txt)" }] });
  await page.goto("/#/sources");
  await expect(page.getByTestId("plugin-error")).toContainText("instruction budget");
  await mockApi(page, { plugins: [] });
  await page.reload();
  await expect(page.getByTestId("plugins-empty")).toBeVisible();
});
