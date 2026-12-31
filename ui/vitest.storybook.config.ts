import { storybookTest } from "@storybook/addon-vitest/vitest-plugin";
import { playwright } from "@vitest/browser-playwright";
import { defineConfig, type Plugin } from "vitest/config";

// #481: story files count in the coverage (several design-system stories define
// their component inline). Vitest always excludes test files, so take them back.
const countStories: Plugin = {
  name: "auris-count-stories",
  configureVitest({ vitest }) {
    const { coverage, include } = vitest.config;
    coverage.exclude = coverage.exclude.filter((glob) => !include.includes(glob) && !glob.includes(".stories."));
  },
};

// #481/#1052: every story runs in Chromium as a test (render, play function, axe
// check). Kept apart from vite.config.ts so that `npm test` needs no browser.
export default defineConfig({
  plugins: [storybookTest({ configDir: ".storybook" }), countStories],
  test: {
    browser: {
      enabled: true,
      headless: true,
      provider: playwright(),
      instances: [{ browser: "chromium" }],
    },
    // No `include`: only the modules the stories load are counted.
    coverage: {
      // istanbul, not v8: v8 loses the source positions of the story files on Linux.
      provider: "istanbul",
      exclude: [".storybook/**", "**/*.css"],
      reporter: ["text", "json-summary"],
      reportsDirectory: "coverage/storybook",
    },
  },
});
