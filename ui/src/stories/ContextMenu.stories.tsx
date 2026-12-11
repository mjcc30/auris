import type { Meta, StoryObj } from "@storybook/react";
import { expect, fn, userEvent } from "storybook/test";
import { ContextMenu } from "../components/ContextMenu";
import { Icon } from "../Icon";

const meta = {
  title: "1. Composants/ContextMenu",
  component: ContextMenu,
  parameters: { layout: "fullscreen" },
  decorators: [
    (Story: React.ComponentType) => (
      <div style={{ position: "relative", height: "100vh" }}>
        <Story />
      </div>
    ),
  ],
  args: { x: 120, y: 80, title: "Morceau — AFT 1211 SG", onClose: fn() },
} satisfies Meta<typeof ContextMenu>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Simple: Story = {
  args: {
    children: (
      <>
        <div className="ctx-item"><Icon name="play" size={16} filled /> Lire maintenant</div>
        <div className="ctx-item"><Icon name="plus" size={16} /> Ajouter à la file d'attente</div>
        <div className="ctx-item"><Icon name="heart" size={16} /> Ajouter aux favoris</div>
      </>
    ),
  },
};

/** Interaction test: clicking the overlay calls onClose. */
export const FermetureOverlay: Story = {
  args: Simple.args,
  play: async ({ canvasElement, args }) => {
    const overlay = canvasElement.querySelector(".menu-overlay");
    await expect(overlay).not.toBeNull();
    await userEvent.click(overlay as Element);
    await expect(args.onClose).toHaveBeenCalled();
  },
};

/** Menu anchored near the bottom-right corner: it must flip inside the viewport. */
export const CoinInferieurDroit: Story = {
  args: {
    ...Simple.args,
    x: 1300,
    y: 800,
  },
  play: async ({ canvasElement }) => {
    const menu = canvasElement.querySelector(".ctx-menu") as HTMLElement;
    await expect(menu).not.toBeNull();
    const r = menu.getBoundingClientRect();
    await expect(r.right).toBeLessThanOrEqual(window.innerWidth);
    await expect(r.bottom).toBeLessThanOrEqual(window.innerHeight);
  },
};
