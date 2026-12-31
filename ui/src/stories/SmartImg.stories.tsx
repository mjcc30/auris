import type { Meta, StoryObj } from "@storybook/react";
import { expect, waitFor } from "storybook/test";
import { SmartImg } from "../components/SmartImg";

// staticDirs serves ui/public, so /icon-192.png resolves in Storybook.
const meta = {
  title: "1. Composants/SmartImg",
  component: SmartImg,
  args: { local: "/icon-192.png", icon: "note", size: 44 },
} satisfies Meta<typeof SmartImg>;
export default meta;
type Story = StoryObj<typeof meta>;

export const PochetteLocale: Story = {
  play: async ({ canvasElement }) => {
    const img = canvasElement.querySelector("img");
    await expect(img).not.toBeNull();
    // The address comes once the picture is seen near the screen (#1059).
    await waitFor(() => expect(img).toHaveAttribute("src", "/icon-192.png"));
  },
};

export const RepliSurIcone: Story = {
  args: { local: null, fallback: null, icon: "folder" },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector("img")).toBeNull();
    await expect(canvasElement.querySelector("svg")).not.toBeNull();
  },
};

/** Broken local URL falls back to the external image after onError. */
export const RepliExterne: Story = {
  // Broken without a request: a missing file takes the busy dev server over a second to answer.
  args: { local: "data:,", fallback: "/icon-192.png", icon: "note" },
  play: async ({ canvasElement }) => {
    const img = canvasElement.querySelector("img");
    await expect(img).not.toBeNull();
    await waitFor(() => expect(img).toHaveAttribute("src", "/icon-192.png"));
  },
};
