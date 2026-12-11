import type { Meta, StoryObj } from "@storybook/react";
import { expect, fn, userEvent, within } from "storybook/test";
import { FacetCard } from "../components/FacetCard";

const meta = {
  title: "1. Composants/FacetCard",
  component: FacetCard,
  args: {
    coverUrl: null,
    icon: "folder",
    title: "Ma musique (PC)",
    sub: "1 234 titres · 87 albums",
    onClick: fn(),
  },
} satisfies Meta<typeof FacetCard>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Simple: Story = {};

export const AvecPochette: Story = { args: { coverUrl: "/icon-192.png", icon: "note", title: "Donna Summer", sub: "I Feel Love (Long Version)" } };

/** Source tile (#459): flat card with actions contained in the cover. */
export const TuileSource: Story = {
  args: {
    tile: true,
    title: "Toutes les sources",
    sub: "3 sources actives",
    fav: true,
    onToggleFav: fn(),
    pinned: false,
    onTogglePin: fn(),
    dot: <span className="dot ok" title="source OK" />,
  },
  play: async ({ canvasElement, args }) => {
    const canvas = within(canvasElement);
    const heart = canvas.getByRole("button", { name: /favoris/i });
    await userEvent.click(heart);
    await expect(args.onToggleFav).toHaveBeenCalled();
    // stopPropagation: the card itself must not trigger onClick
    await expect(args.onClick).not.toHaveBeenCalled();
  },
};

export const Ronde: Story = { args: { round: true, icon: "radio", title: "FIP", sub: "Radio publique" } };

export const TitreLong: Story = {
  args: { title: "Les 100 Plus Belles Chansons Disney – SCD [Flac-48khz] — édition deluxe remastérisée 2024", sub: "231 titres" },
};
