import { defineConfig } from "@playwright/test";

// Les scénarios e2e tournent contre un backend mock (e2e/mock-server.mjs) qui sert
// ui/dist + /api/* + /ws : aucun binaire Rust ni aucune source audio requis.
export default defineConfig({
  testDir: "./e2e",
  timeout: 30_000,
  fullyParallel: false,
  workers: 1,
  retries: process.env.CI ? 1 : 0,
  reporter: [["list"]],
  use: {
    baseURL: "http://127.0.0.1:4173",
    viewport: { width: 1600, height: 900 },
  },
  webServer: {
    command: "node e2e/mock-server.mjs",
    url: "http://127.0.0.1:4173/api/state",
    reuseExistingServer: !process.env.CI,
    timeout: 30_000,
    env: { PORT: "4173" },
  },
});
