import type { StorybookConfig } from "@storybook/react-vite";

const config: StorybookConfig = {
  stories: ["../src/stories/**/*.mdx", "../src/stories/**/*.stories.@(ts|tsx)"],
  addons: ["@storybook/addon-docs", "@storybook/addon-a11y"],
  framework: {
    name: "@storybook/react-vite",
    options: {},
  },
  staticDirs: ["../public"],
  typescript: {
    reactDocgen: "react-docgen-typescript",
  },
  async viteFinal(viteConfig) {
    // #481 : instrument src/** (story files included — several design-system
    // stories define their component inline) so that `test-storybook
    // --coverage` works on the static build. addon-coverage can't be used
    // here: its preset hard-excludes **/*.stories.*.
    const istanbul = (await import("vite-plugin-istanbul")).default;
    viteConfig.build = viteConfig.build ?? {};
    viteConfig.build.sourcemap = true;
    viteConfig.plugins ??= [];
    viteConfig.plugins.push(
      istanbul({
        include: ["src/**/*.{ts,tsx}"],
        exclude: ["src/**/*.test.{ts,tsx}", "src/**/*.d.ts"],
        extension: [".ts", ".tsx"],
        forceBuildInstrument: true,
      }),
    );
    return viteConfig;
  },
};

export default config;
