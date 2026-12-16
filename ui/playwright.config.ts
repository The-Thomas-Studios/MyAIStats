import { defineConfig } from "@playwright/test";

// Smoke tests run the production build with `/api` mocked from e2e/fixtures (synthetic data),
// so they need neither the Rust backend nor network access.
//
// Software WebGL (SwiftShader) is turned on only for the tests tagged @webgl (the City screen).
// With it on for the whole suite, CI runners without a GPU slowed down every browser that had
// rendered the City until pages and contexts timed out in later, unrelated tests.
const webgl = ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"];

export default defineConfig({
  testDir: "e2e",
  timeout: 30_000,
  retries: process.env.CI ? 1 : 0,
  // On CI the list reporter adds each test's duration to the log.
  reporter: process.env.CI ? [["github"], ["list"]] : "list",
  use: {
    baseURL: "http://localhost:4173",
    viewport: { width: 1440, height: 900 },
    trace: "off",
  },
  projects: [
    { name: "app", grepInvert: /@webgl/ },
    // Software WebGL renders slowly on CI (the City test takes about 27 s there, 7 s locally).
    { name: "webgl", grep: /@webgl/, timeout: 90_000, use: { launchOptions: { args: webgl } } },
  ],
  webServer: {
    // CI builds the UI in an earlier step.
    command: process.env.CI ? "pnpm preview" : "pnpm build && pnpm preview",
    url: "http://localhost:4173",
    reuseExistingServer: !process.env.CI,
    timeout: 180_000,
  },
});
