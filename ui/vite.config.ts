import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  test: {
    // tests unitaires vitest = src/ uniquement ; e2e/ est réservé à Playwright
    include: ["src/**/*.test.{ts,tsx}"],
    coverage: {
      provider: "v8",
      include: ["src/**/*.{ts,tsx}"],
      exclude: ["src/**/*.test.{ts,tsx}", "src/main.tsx"],
      reporter: ["text", "lcov"],
      // seuils planchers (gate CI) : la logique pure testée est couverte, les
      // composants (App.tsx, components/, views/) restent à couvrir -> à relever
      thresholds: { statements: 3, branches: 3, functions: 2, lines: 3 },
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
  },
  server: {
    port: 5173,
    proxy: {
      "/api": "http://127.0.0.1:3000",
      "/ws": { target: "ws://127.0.0.1:3000", ws: true },
    },
  },
});
