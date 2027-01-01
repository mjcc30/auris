import { useState } from "react";
import type { Meta, StoryObj } from "@storybook/react";
import { expect, userEvent, within } from "storybook/test";
import { TabBar } from "../components/TabBar";
import type { View } from "../views/types";

function StatefulTabBar({ initial }: { initial: View }) {
  const [view, setView] = useState<View>(initial);
  return <TabBar view={view} setView={setView} />;
}

const meta = {
  title: "1. Composants/TabBar",
  component: StatefulTabBar,
  // The tab bar is only visible below 880px (replaces the sidebar rail):
  // force it visible in the story whatever the viewport.
  parameters: { layout: "fullscreen" },
  globals: { viewport: { value: "mobile" } },
  decorators: [
    (Story: React.ComponentType) => (
      <>
        <style>{`.tabbar { display: flex !important; }`}</style>
        <div style={{ height: "100vh", display: "flex", flexDirection: "column", justifyContent: "flex-end" }}>
          <Story />
        </div>
      </>
    ),
  ],
  args: { initial: "home" },
} satisfies Meta<typeof StatefulTabBar>;
export default meta;
type Story = StoryObj<typeof meta>;

export const AccueilActif: Story = {};

export const ReglagesActif: Story = { args: { initial: "settings" } };

/** Interaction test: clicking a tab moves aria-current="page". */
export const ChangeOnglet: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const accueil = canvas.getByRole("button", { name: /Accueil/ });
    await expect(accueil).toHaveAttribute("aria-current", "page");
    const reglages = canvas.getByRole("button", { name: /Réglages/ });
    await userEvent.click(reglages);
    await expect(reglages).toHaveAttribute("aria-current", "page");
    await expect(accueil).not.toHaveAttribute("aria-current");
  },
};
