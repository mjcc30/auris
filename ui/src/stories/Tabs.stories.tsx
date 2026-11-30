import { useState } from "react";
import type { Meta, StoryObj } from "@storybook/react";
import { expect, userEvent, within } from "storybook/test";
import { Icon } from "../Icon";

/** Onglets `.np-tabs` (panneau lecture en cours : Pochette / Infos / Paroles). */
function Tabs({ tabs, initial }: { tabs: string[]; initial: number }) {
  const [active, setActive] = useState(initial);
  return (
    <div className="np-tabs" style={{ maxWidth: 420 }}>
      {tabs.map((t, i) => (
        <button key={t} className={`np-tab${i === active ? " active" : ""}`} onClick={() => setActive(i)}>{t}</button>
      ))}
      <button className="np-close" aria-label="Fermer"><Icon name="close" size={16} /></button>
    </div>
  );
}

const meta = {
  title: "1. Composants/Tabs",
  component: Tabs,
  args: { tabs: ["Pochette", "Infos", "Paroles"], initial: 0 },
} satisfies Meta<typeof Tabs>;
export default meta;
type Story = StoryObj<typeof meta>;

export const PochetteActive: Story = {};
export const InfosActive: Story = { args: { initial: 1 } };

/** Test d'interaction : clic sur « Paroles » active l'onglet. */
export const ChangeDnglet: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const tab = canvas.getByRole("button", { name: "Paroles" });
    await userEvent.click(tab);
    await expect(tab).toHaveClass("np-tab active");
  },
};
