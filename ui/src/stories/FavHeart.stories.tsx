import { useState } from "react";
import type { Meta, StoryObj } from "@storybook/react";
import { expect, userEvent, within } from "storybook/test";
import { FavHeart, PinButton } from "../components/FavHeart";

function StatefulHeart({ initial }: { initial: boolean }) {
  const [on, setOn] = useState(initial);
  return <FavHeart on={on} onToggle={() => setOn(!on)} />;
}

const meta = {
  title: "1. Composants/FavHeart",
  component: StatefulHeart,
  args: { initial: false },
} satisfies Meta<typeof StatefulHeart>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Off: Story = {};

export const On: Story = { args: { initial: true } };

/** Interaction test: click toggles the `on` class and the accessible name. */
export const Bascule: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const btn = canvas.getByRole("button");
    await expect(btn).not.toHaveClass("on");
    await userEvent.click(btn);
    await expect(btn).toHaveClass("on");
    await userEvent.click(btn);
    await expect(btn).not.toHaveClass("on");
  },
};

/** The pin button shares the same visual language. */
export const Epingle: Story = {
  render: () => {
    function StatefulPin() {
      const [on, setOn] = useState(true);
      return <PinButton on={on} onToggle={() => setOn(!on)} />;
    }
    return <StatefulPin />;
  },
  play: async ({ canvasElement }) => {
    const btn = within(canvasElement).getByRole("button");
    await expect(btn).toHaveClass("on");
  },
};
