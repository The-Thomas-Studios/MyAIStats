import { expect, test, type Page } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import incognito from "./fixtures/api-incognito.json" with { type: "json" };
import { bodiesOf, mockApi } from "./mock";

test("turning on the phone view asks for consent, then shows a one-time QR code", async ({ page }) => {
  const calls = await mockApi(page, {
    phone_link: { ...fixtures.phone_link, expiresAt: Date.now() + 10 * 60_000 },
    phone_status: { ...fixtures.phone_status, running: true, devices: [{ kind: "iPhone", pairedAt: Date.now() - 3_600_000, lastSeen: Date.now() - 60_000 }] },
  });
  await page.goto("/#/settings#network");
  await page.getByRole("switch", { name: "Phone view" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("never the internet");
  await expect(dialog).toContainText("one-time link");
  await dialog.getByRole("button", { name: "Turn on" }).click();
  await expect.poll(() => bodiesOf(calls, "settings_set").at(-1)?.settings).toMatchObject({ phoneView: true });
  const box = page.getByTestId("phone-view");
  await expect(box.getByTestId("phone-device")).toContainText("iPhone");
  await box.getByTestId("phone-new-link").click();
  await expect(box.getByTestId("phone-qr").locator("svg")).toBeVisible();
  await expect(box.getByTestId("phone-left")).toContainText(/Expires in (10:00|9:5\d)/);
  // The secret part of the link is never shown as text.
  await expect(box).not.toContainText(fixtures.phone_link.url.split("t=")[1]);
  await box.getByLabel("Link lifetime").selectOption("30");
  await expect.poll(() => bodiesOf(calls, "settings_set").at(-1)?.settings).toMatchObject({ phoneLinkMinutes: 30 });
  await box.getByTestId("phone-disconnect").click();
  await expect.poll(() => calls.includes("phone_disconnect_all")).toBe(true);
});

/** Serve the phone page as the computer would, with `summary` (or a status) behind it. */
async function phone(page: Page, summary: unknown, status = 200) {
  await page.route("**/phone/", (r) => r.fulfill({ contentType: "text/html", body: fixtures.phone_page }));
  await page.route("**/phone/api/summary", (r) => (status === 200 ? r.fulfill({ json: summary }) : r.fulfill({ status })));
  await page.goto("/phone/");
}

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

  test("the page shows totals, limits, tools and sessions", async ({ page }) => {
    await phone(page, fixtures.phone_summary);
    await expect(page.getByTestId("phone-tiles")).toContainText("Today");
    await expect(page.getByTestId("phone-limits").getByTestId("phone-limit")).toHaveCount(fixtures.phone_summary.limits.length);
    await expect(page.getByTestId("phone-tools")).toContainText(fixtures.phone_summary.tools[0].name);
    await expect(page.getByText("Read-only", { exact: true })).toBeVisible();
    // Fits the phone: nothing scrolls sideways.
    const wide = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
    expect(wide).toBe(false);
  });

  test("incognito applies", async ({ page }) => {
    await phone(page, incognito.phone_summary);
    await expect(page.getByText("Incognito", { exact: true })).toBeVisible();
    await expect(page.getByTestId("phone-projects")).toContainText("Project A");
    for (const p of fixtures.phone_summary.projects) await expect(page.getByTestId("phone-projects")).not.toContainText(p.name);
  });

  test("a disconnected phone is told to scan again", async ({ page }) => {
    await phone(page, null, 401);
    await expect(page.getByText("This device was disconnected")).toBeVisible();
  });
});
