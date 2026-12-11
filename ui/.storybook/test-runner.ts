// #481 — test-runner hook: one axe JSON report per story, uploaded as a CI
// artifact (storybook-axe/). Pass/fail on violations is handled by the
// built-in a11y test (`a11y.test: "error"` in .storybook/preview.tsx); this
// hook only records the structured axe result.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { TestRunnerConfig } from "@storybook/test-runner";
import { injectAxe } from "axe-playwright";

const OUT_DIR = join(process.cwd(), "storybook-axe");

interface AxeWindow {
  axe: { run: (context?: unknown) => Promise<Record<string, unknown>> };
}

const config: TestRunnerConfig = {
  async postVisit(page, context) {
    try {
      await injectAxe(page);
      const result = await page.evaluate(
        () => (window as unknown as AxeWindow).axe.run("#storybook-root"),
      );
      mkdirSync(OUT_DIR, { recursive: true });
      const file = context.id.replace(/[^a-zA-Z0-9]+/g, "_") + ".json";
      writeFileSync(
        join(OUT_DIR, file),
        JSON.stringify(
          {
            id: context.id,
            title: context.title,
            name: context.name,
            url: page.url(),
            checkedAt: new Date().toISOString(),
            ...result,
          },
          null,
          2,
        ),
      );
    } catch (e) {
      // Never fail the run because the report could not be written.
      console.error(`axe report failed for ${context.id}:`, e);
    }
  },
};

export default config;
