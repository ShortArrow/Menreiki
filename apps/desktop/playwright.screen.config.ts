import { defineConfig } from "@playwright/test";

const port = 1431;

// Tests of the real screen code in a browser without a window. The Rust side
// is replaced by fixed answers, so they need no app, no PDF and no Windows.
// They use the Chrome already installed; Playwright downloads nothing.
export default defineConfig({
  testDir: "./screen",
  reporter: [["list"]],
  use: {
    baseURL: `http://localhost:${port}`,
    channel: "chrome",
    headless: true,
    locale: "en-US",
    viewport: { width: 1280, height: 800 },
  },
  webServer: {
    command: `node node_modules/vite/bin/vite.js --port ${port}`,
    url: `http://localhost:${port}`,
    reuseExistingServer: false,
  },
});
