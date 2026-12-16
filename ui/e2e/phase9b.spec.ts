/// <reference lib="dom" />
import { expect, test, type Page } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import { bodiesOf, mockApi } from "./mock";

const routes = ["", "tokens", "tools", "savings", "agents", "efficiency", "time", "projects", "sessions", "limits", "wrapped", "city", "reports", "achievements", "sources", "settings"];

// Real (synthetic) project names from the plain fixtures. Names that are ordinary words or the
// app's own name ("notes", "infra", "myaistats") also occur in UI text, so only distinctive
// ones are searched for; paths and the note are searched for in full.
const projects = (fixtures.facets.projects as { id: string }[]).map((p) => p.id);
const distinctive = projects.filter((n) => !["notes", "infra", "myaistats"].includes(n));
const NOTE = "request router";

async function html(page: Page): Promise<string> {
  return page.evaluate(() => {
    const values = Array.from(document.querySelectorAll("input, textarea")).map((e) => (e as HTMLInputElement).value);
    return document.documentElement.outerHTML + "\n" + values.join("\n") + "\n" + document.title;
  });
}

test("palette: Ctrl+K opens it and typing part of a project name opens a matching session", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/");
  // The shortcut is bound once the shell has mounted.
  await expect(page.getByTestId("palette-open")).toBeVisible();
  await page.keyboard.press("Control+k");
  await expect(page.getByTestId("palette")).toBeVisible();
  // A screen by its English name.
  await page.getByTestId("palette-input").fill("ach");
  await expect(page.getByTestId("palette-item").first()).toContainText("Achievements");

  const project = (fixtures.sessions.rows as { project: string | null }[]).find((r) => r.project && r.project.length > 5)!.project!;
  await page.getByTestId("palette-input").fill(project.slice(0, 5));
  const session = page.locator('[data-testid="palette-item"][data-kind="session"]').first();
  await expect(session).toBeVisible();
  await expect
    .poll(() => bodiesOf(calls, "sessions").some((b) => (b.query as { search?: string })?.search === project.slice(0, 5)))
    .toBe(true);
  // Keyboard only: move to the session and open it.
  const items = page.getByTestId("palette-item");
  const kinds = await items.evaluateAll((els) => els.map((e) => e.getAttribute("data-kind")));
  for (let i = 0; i < kinds.indexOf("session"); i++) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#\/sessions/);
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page.getByTestId("palette")).toHaveCount(0);
});

test("palette: actions switch the theme and recent items come first", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/");
  await expect(page.getByTestId("palette-open")).toBeVisible();
  await page.keyboard.press("Control+k");
  await page.getByTestId("palette-input").fill("neon");
  await expect(page.getByTestId("palette-item").first()).toContainText("Neon");
  await page.keyboard.press("Enter");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "neon");
  expect(bodiesOf(calls, "settings_set").at(-1)).toMatchObject({ settings: { theme: "neon" } });
  await page.keyboard.press("Control+k");
  await expect(page.getByTestId("palette-item").first()).toContainText("Neon");
});

test("incognito: no real project name, path or note on any screen; the badge shows; data is unchanged", async ({ page }) => {
  const calls = await mockApi(page);
  await page.goto("/#/projects");
  await expect(page.getByText(distinctive[0]).first()).toBeVisible();
  await page.keyboard.press("Control+Shift+H");
  await expect(page.getByTestId("incognito-badge")).toBeVisible();
  expect(bodiesOf(calls, "settings_set").at(-1)).toMatchObject({ settings: { incognito: true } });
  for (const r of routes) {
    await page.goto(`/#/${r}`);
    await page.waitForLoadState("networkidle");
    await page.waitForTimeout(300);
    const text = await html(page);
    for (const name of distinctive) expect(text, `${r || "overview"} shows ${name}`).not.toContain(name);
    expect(text, `${r || "overview"} shows a path`).not.toContain("/home/demo/");
    expect(text, `${r || "overview"} shows the note`).not.toContain(NOTE);
  }
  // A session drawer: the note editor is replaced by a hint.
  await page.goto("/#/sessions");
  await page.getByTestId("session-row").first().click();
  await expect(page.getByRole("dialog")).toBeVisible();
  const text = await html(page);
  for (const name of distinctive) expect(text).not.toContain(name);
  // Turning it off from the badge.
  await page.keyboard.press("Escape");
  await page.getByTestId("incognito-badge").click();
  await expect(page.getByTestId("incognito-badge")).toHaveCount(0);
  expect(calls).not.toContain("note_set");
});

test("themes: every theme applies from Settings, and a custom accent is fitted for contrast", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/settings");
  for (const name of ["neon", "terminal", "pastel", "light", "dark"]) {
    await page.getByTestId(`theme-${name}`).click();
    await expect(page.locator("html")).toHaveAttribute("data-theme", name);
  }
  await page.getByTestId("theme-pastel").click();
  await expect(page.locator("html")).toHaveAttribute("data-mode", "light");
  // Pure yellow is unreadable on white: it is darkened.
  await page.getByTestId("accent-input").evaluate((el: HTMLInputElement) => {
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    set.call(el, "#ffff00");
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
  const accent = await page.evaluate(() => document.documentElement.style.getPropertyValue("--accent"));
  expect(accent).toMatch(/^#[0-9a-f]{6}$/);
  expect(accent).not.toBe("#ffff00");
  await page.getByTestId("accent-reset").click();
  await expect.poll(() => page.evaluate(() => document.documentElement.style.getPropertyValue("--accent"))).toBe("");
});
