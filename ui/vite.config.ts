import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

export default defineConfig({
  // #480 : base overridable à la build pour les previews Pages /pr/<n>/
  // (VITE_BASE=/auris/pr/<n>/). Défaut "/" inchangé (binaire embarqué, e2e, storybook).
  base: process.env.VITE_BASE || "/",
  plugins: [react()],
  test: {
    // tests unitaires vitest = src/ uniquement ; e2e/ est réservé à Playwright
    include: ["src/**/*.test.{ts,tsx}"],
    coverage: {
      provider: "v8",
      include: ["src/**/*.{ts,tsx}"],
      exclude: ["src/**/*.test.{ts,tsx}", "src/main.tsx"],
      // json-summary alimente le scoring UX/UI/DX (#479, tools/uxdx_score.py)
      reporter: ["text", "lcov", "json-summary"],
      // seuils planchers (ratchet coverage, #479) : relevés au niveau réel mesuré
      // (10,3/10,9/5,8/11,5 %) avec une petite marge anti-flaky -> à monter
      // progressivement. Le score précis est ratcheté par tools/uxdx-baseline.json.
      thresholds: { statements: 10, branches: 10, functions: 5, lines: 10 },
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
