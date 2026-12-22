import { expect, test } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import { bodiesOf, mockApi } from "./mock";

const eff = fixtures.efficiency;

test("the efficiency page shows health, losses, context, compactions, unused items and permissions", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/efficiency");
  await expect(page.getByRole("heading", { name: "Efficiency", level: 1 })).toBeVisible();
  await expect.poll(() => bodiesOf(calls, "efficiency")[0]).toHaveProperty("filters");
  for (const id of ["eff-health", "eff-losses", "eff-context", "eff-compact", "eff-unused", "eff-perm"]) {
    await expect(page.getByTestId(id)).toBeVisible();
  }
  // Worst sessions carry a grade and the reasons for it.
  const worst = page.getByTestId("eff-health").getByTestId("eff-session");
  await expect(worst).toHaveCount(eff.health.worst.length);
  await expect(worst.first().getByTestId("grade")).toContainText(eff.health.worst[0].grade);
  // Context tips and the largest parts.
  await expect(page.getByTestId("eff-tip")).toHaveCount(Math.min(4, eff.context.tips.length));
  await expect(page.getByTestId("eff-context")).toContainText(eff.context.parts[0].name.split("/").pop()!);
  // Unused MCP servers and skills.
  await expect(page.getByTestId("eff-unused-row")).toHaveCount(eff.unused.items.length);
  await expect(page.getByTestId("eff-unused-row").first()).toContainText(eff.unused.items[0].name);
  // Tools that do not write the data say so instead of showing zeros.
  await expect(page.getByTestId("eff-silent").first()).toContainText("does not write");
});

test("suggested permission rules are only shown and copied, never written", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const calls = await mockApi(page);
  await page.goto("/#/efficiency");
  const rules = page.getByTestId("eff-rules");
  await expect(rules).toContainText('"allow"');
  for (const r of eff.permissions.allow) await expect(rules).toContainText(r);
  await page.getByTestId("eff-copy-rules").click();
  await expect(page.getByTestId("eff-copy-rules")).toContainText("Copied");
  const text = await page.evaluate(() => navigator.clipboard.readText());
  expect(JSON.parse(text)).toEqual({ permissions: { allow: eff.permissions.allow, deny: eff.permissions.deny } });
  // Nothing was sent to the backend to change settings.
  expect(calls.filter((c) => /(_set|_write|_save)$|^(set|write|save)_/.test(c))).toEqual([]);
});

test("a worst session opens in the drawer with its grade and agent tree", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/efficiency");
  await page.getByTestId("eff-health").getByTestId("eff-session").first().click();
  await expect(page).toHaveURL(/#\/sessions/);
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.getByRole("radio", { name: "Agents & health" }).click();
  const tab = page.getByTestId("session-health");
  await expect(tab).toBeVisible();
  expect(bodiesOf(calls, "session_tree")[0]).toMatchObject({ source: fixtures.session_detail.session.source });
  await expect(tab.getByTestId("tree-node")).toHaveCount(fixtures.session_tree.nodes.length);
  await expect(tab).toContainText("Main agent");
  if (fixtures.session_tree.health) await expect(tab.getByTestId("grade")).toContainText(fixtures.session_tree.health.grade);
});
