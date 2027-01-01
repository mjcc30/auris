import type { Preview } from "@storybook/react";

import "../src/styles.css";

const preview: Preview = {
  initialGlobals: { viewport: { value: "desktop" } },
  parameters: {
    controls: { expanded: true },
    backgrounds: {
      default: "dark",
      values: [
        { name: "dark", value: "#121212" },
        { name: "surface", value: "#181818" },
      ],
    },
    viewport: {
      viewports: {
        desktop: { name: "Desktop 1440", styles: { width: "1440px", height: "900px" } },
        tablet: { name: "Tablette 834", styles: { width: "834px", height: "1112px" } },
        mobile: { name: "Mobile 390", styles: { width: "390px", height: "844px" } },
      },
    },
    a11y: {
      // WCAG AA : contraste, focus visible, nommage des contrôles (#159, #112)
      config: { rules: [{ id: "color-contrast", enabled: true }] },
      options: {},
      // #481: any axe violation fails the story test
      test: "error",
    },
  },
  decorators: [
    (Story) => (
      <div style={{ minHeight: "100vh", background: "var(--bg)", color: "var(--text)", padding: 24 }}>
        <Story />
      </div>
    ),
  ],
};

export default preview;
