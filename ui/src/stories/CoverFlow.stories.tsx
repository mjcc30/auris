import type { Meta, StoryObj } from "@storybook/react";
import { expect, fn, userEvent, within } from "storybook/test";
import { CoverFlow, type CoverFlowItem } from "../components/CoverFlow";

const items: CoverFlowItem[] = [
  { id: "a1", title: "Ride The Lightning", sub: "Metallica — 8 titres", img: null },
  { id: "a2", title: "Donna Summer", sub: "I Feel Love — 1977", img: null },
  { id: "a3", title: "Random Access Memories", sub: "Daft Punk — 13 titres", img: null },
  { id: "a4", title: "Kind of Blue", sub: "Miles Davis — 5 titres", img: null },
  { id: "a5", title: "Dummy", sub: "Portishead — 10 titres", img: null },
];

const meta = {
  title: "1. Composants/CoverFlow",
  component: CoverFlow,
  parameters: { layout: "fullscreen" },
  args: { items, onOpen: fn() },
} satisfies Meta<typeof CoverFlow>;
export default meta;
type Story = StoryObj<typeof meta>;

export const CinqPochettes: Story = {};

export const Vide: Story = { args: { items: [] } };

/** Interaction test: ArrowRight moves the centered item (aria-current). */
export const Clavier: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const group = canvas.getByRole("group", { name: /Cover Flow/ });
    group.focus();
    const first = canvas.getByRole("button", { name: "Ride The Lightning" });
    await expect(first).toHaveAttribute("aria-current", "true");
    await userEvent.keyboard("{ArrowRight}");
    const second = canvas.getByRole("button", { name: "Donna Summer" });
    await expect(second).toHaveAttribute("aria-current", "true");
  },
};

/** Interaction test: clicking a side cover centers it; clicking the center opens it. */
export const Clic: Story = {
  args: { onOpen: fn() },
  play: async ({ canvasElement, args }) => {
    const canvas = within(canvasElement);
    await userEvent.click(canvas.getByRole("button", { name: "Kind of Blue" }));
    await expect(canvas.getByRole("button", { name: "Kind of Blue" })).toHaveAttribute("aria-current", "true");
    await userEvent.click(canvas.getByRole("button", { name: "Kind of Blue" }));
    await expect(args.onOpen).toHaveBeenCalledWith(expect.objectContaining({ id: "a4" }));
  },
};
