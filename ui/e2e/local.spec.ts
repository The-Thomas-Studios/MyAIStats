import { expect, test } from "@playwright/test";
import fixtures from "./fixtures/api.json" with { type: "json" };
import { bodiesOf, mockApi } from "./mock";

test("tools show local models with their cloud equivalent", async ({ page }) => {
  await mockApi(page);
  await page.goto("/#/tools");
  const card = page.getByTestId("local-models");
  await expect(card.getByTestId("local-model-row")).toHaveCount(fixtures.local_models.models.length);
  const first = fixtures.local_models.models[0];
  await expect(card.getByTestId("local-model-row").first()).toContainText(first.model);
  await expect(card.getByTestId("local-model-row").first()).toContainText(first.equivalent.split("/").pop()!);
  await expect(card).toContainText("tok/s");
  await expect(card.getByTestId("local-cloud-cost")).toContainText("$");
});

test("without local data the card says the tools write no logs and links to the setting", async ({ page }) => {
  await mockApi(page, { local_models: { models: [], requests: 0, tokens: 0, busyMs: 0, cloudCost: 0, ever: false } });
  await page.goto("/#/tools");
  const card = page.getByTestId("local-models");
  await expect(card.getByTestId("local-off")).toContainText("write no token logs");
  await card.getByRole("link", { name: "Open Settings" }).click();
  await expect(page).toHaveURL(/#\/settings#network$/);
});

test("turning on the Ollama proxy asks for consent, then shows where to point the tool", async ({ page }) => {
  const calls = await mockApi(page, {
    local_status: [
      { ...fixtures.local_status[0], enabled: true, running: true, requests: 3, lastAt: Date.now() - 60_000 },
      fixtures.local_status[1],
    ],
  });
  await page.goto("/#/settings#network");
  await page.getByRole("switch", { name: "Count Ollama requests" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("127.0.0.1 only");
  await expect(dialog).toContainText("prompts and answers are never saved");
  await dialog.getByRole("button", { name: "Turn on" }).click();
  await expect.poll(() => bodiesOf(calls, "settings_set").at(-1)?.settings).toMatchObject({ localOllama: true });
  const details = page.getByTestId("local-proxy-ollama");
  await expect(details).toContainText("Listening on http://127.0.0.1:11435");
  await expect(details).toContainText("3 requests counted");
  await expect(details).toContainText("OLLAMA_HOST=127.0.0.1:11435");
  await details.getByLabel("Port").fill("11500");
  await details.getByLabel("Port").blur();
  await expect.poll(() => bodiesOf(calls, "settings_set").at(-1)?.settings).toMatchObject({ localOllamaPort: 11500 });
  await expect(page.getByTestId("local-proxy-lmstudio")).toHaveCount(0);
});

test("a port that is taken is reported", async ({ page }) => {
  await mockApi(page, {
    settings_get: { ...fixtures.settings_get, localLmstudio: true },
    local_status: [fixtures.local_status[0], { ...fixtures.local_status[1], enabled: true, error: "127.0.0.1:1235: Address already in use" }],
  });
  await page.goto("/#/settings#network");
  await expect(page.getByTestId("local-proxy-error")).toContainText("Address already in use");
});
