import { defineConfig } from "@playwright/test";

// Tests of plain functions. They open no browser and no app, so they run
// anywhere, unlike the ones in e2e.
export default defineConfig({
  testDir: "./unit",
  reporter: [["list"]],
});
