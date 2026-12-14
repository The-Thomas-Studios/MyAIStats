import type { Page } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };

type Json = Record<string, unknown>;

/** Serve every `/api/<cmd>` from the recorded fixtures; settings changes are kept in memory. */
export async function mockApi(page: Page, overrides: Json = {}) {
  const data: Json = structuredClone({ ...fixtures, ...overrides });
  const calls: string[] = [];
  await page.route("**/api/*", async (route) => {
    const cmd = new URL(route.request().url()).pathname.split("/").pop()!;
    calls.push(cmd);
    let body: unknown = data[cmd] ?? null;
    if (cmd === "settings_set") {
      const args = route.request().postDataJSON() as { settings: Json };
      data.settings_get = args.settings;
      body = args.settings;
    }
    await route.fulfill({ json: { ok: true, data: body } });
  });
  return calls;
}
