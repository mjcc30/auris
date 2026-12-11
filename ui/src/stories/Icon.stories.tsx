import type { Meta, StoryObj } from "@storybook/react";
import { expect } from "storybook/test";
import { Icon } from "../Icon";

const NAMES = ["home", "note", "folder", "gear", "heart", "play", "search", "usb", "radio", "harp"];

const meta = {
  title: "1. Composants/Icon",
  component: Icon,
  args: { name: "play", size: 24 },
} satisfies Meta<typeof Icon>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Galerie: Story = {
  render: () => (
    <div style={{ display: "flex", flexWrap: "wrap", gap: 16, alignItems: "center" }}>
      {NAMES.map((n) => (
        <span key={n} style={{ display: "flex", flexDirection: "column", alignItems: "center", gap: 4, fontSize: 11 }}>
          <Icon name={n} size={28} />
          {n}
        </span>
      ))}
    </div>
  ),
};

export const Tailles: Story = {
  render: () => (
    <div style={{ display: "flex", gap: 16, alignItems: "flex-end" }}>
      {[16, 24, 48, 72].map((s) => <Icon key={s} name="note" size={s} />)}
    </div>
  ),
};

export const Rempli: Story = {
  args: { name: "heart", filled: true },
  play: async ({ canvasElement }) => {
    const svg = canvasElement.querySelector("svg");
    await expect(svg).not.toBeNull();
    await expect(svg).toHaveAttribute("aria-hidden", "true");
    await expect((svg as SVGElement).style.fill).toBe("currentcolor");
  },
};
