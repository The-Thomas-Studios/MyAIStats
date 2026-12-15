import type { Page } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import incognitoFixtures from "./fixtures/api-incognito.json" with { type: "json" };

type Json = Record<string, unknown>;

/** Command names in call order, plus each request body for assertions on arguments. */
export type Calls = string[] & { bodies: { cmd: string; body: Json }[] };

/** Serve every `/api/<cmd>` from the recorded fixtures; settings changes are kept in memory. While
 *  the settings have incognito on, answers come from the fixtures recorded with the backend's
 *  incognito mode (e2e/fixtures/api-incognito.json). */
export async function mockApi(page: Page, overrides: Json = {}): Promise<Calls> {
  const data: Json = structuredClone({ ...fixtures, ...overrides });
  const calls = Object.assign([] as string[], { bodies: [] as { cmd: string; body: Json }[] });
  await page.route("**/api/*", async (route) => {
    const cmd = new URL(route.request().url()).pathname.split("/").pop()!;
    const body = (route.request().postDataJSON() ?? {}) as Json;
    calls.push(cmd);
    calls.bodies.push({ cmd, body });
    const incognito = (data.settings_get as { incognito?: boolean } | null)?.incognito === true;
    const masked = incognitoFixtures as Json;
    let out: unknown = incognito && cmd !== "settings_get" && cmd in masked && !(cmd in overrides) ? masked[cmd] : (data[cmd] ?? null);
    if (cmd === "sessions" && out) {
      // One recorded page: later pages are empty, like the end of a real list.
      const page = out as { rows: unknown[]; total: number };
      const offset = (body.query as { offset?: number } | undefined)?.offset ?? 0;
      out = { ...page, rows: offset > 0 ? [] : page.rows, total: page.rows.length };
    }
    if (cmd === "settings_set") {
      data.settings_get = body.settings;
      out = body.settings;
    }
    await route.fulfill({ json: { ok: true, data: out } });
  });
  return calls;
}

/** Request bodies sent for one command. */
export function bodiesOf(calls: Calls, cmd: string): Json[] {
  return calls.bodies.filter((b) => b.cmd === cmd).map((b) => b.body);
}
