import { useState } from "react";
import type { Meta, StoryObj } from "@storybook/react";
import { expect, fn, userEvent, within } from "storybook/test";
import type { PackEntry } from "../api";
import { BackgroundCards, ThemeCards } from "../components/AppearanceCards";

const packs: PackEntry[] = [
  { id: "dark", name: "Sombre", builtin: true, preview: false, has_settings: false },
  { id: "ocean", name: "Ocean", builtin: false, preview: true, has_settings: false },
];

function StatefulThemeCards({ initial }: { initial: string }) {
  const [value, setValue] = useState(initial);
  return <ThemeCards value={value} packs={packs} onChange={setValue} />;
}

const meta = {
  title: "1. Composants/AppearanceCards",
  component: StatefulThemeCards,
  args: { initial: "dark" },
} satisfies Meta<typeof StatefulThemeCards>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Themes: Story = {};

/** Interaction test: clicking a card selects it (aria-pressed). */
export const SelectionTheme: Story = {
  args: { initial: "dark" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const clair = canvas.getByRole("button", { name: "Clair" });
    await userEvent.click(clair);
    await expect(clair).toHaveAttribute("aria-pressed", "true");
  },
};

export const ArrierePlan: Story = {
  render: () => {
    function StatefulBg() {
      const [value, setValue] = useState<string | null>(null);
      return <BackgroundCards value={value} onChange={setValue} />;
    }
    return <StatefulBg />;
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const glow = canvas.getByRole("button", { name: /Pochette/ });
    await userEvent.click(glow);
    await expect(glow).toHaveAttribute("aria-pressed", "true");
  },
};

export const ImagePersonnalisee: Story = {
  render: () => (
    <BackgroundCards value="https://example.com/fond.jpg" onChange={fn()} />
  ),
  play: async ({ canvasElement }) => {
    const input = within(canvasElement).getByRole("textbox");
    await expect(input).toHaveValue("https://example.com/fond.jpg");
  },
};
