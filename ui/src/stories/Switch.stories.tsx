import { useState } from "react";
import type { Meta, StoryObj } from "@storybook/react";
import { expect, userEvent, within } from "storybook/test";
import { Switch } from "../components/Switch";

function StatefulSwitch({ initial, label }: { initial: boolean; label: string }) {
  const [v, setV] = useState(initial);
  return <Switch checked={v} onChange={setV} label={label} />;
}

const meta = {
  title: "1. Composants/Switch",
  component: StatefulSwitch,
  args: { initial: true, label: "Flow — mix infini personnalisé" },
} satisfies Meta<typeof StatefulSwitch>;
export default meta;
type Story = StoryObj<typeof meta>;

export const On: Story = {};
export const Off: Story = { args: { initial: false } };

/** Test d'interaction : clic bascule `aria-checked` (role=switch). */
export const Bascule: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const sw = canvas.getByRole("switch", { name: "Flow — mix infini personnalisé" });
    await expect(sw).toHaveAttribute("aria-checked", "true");
    await userEvent.click(sw);
    await expect(sw).toHaveAttribute("aria-checked", "false");
  },
};
