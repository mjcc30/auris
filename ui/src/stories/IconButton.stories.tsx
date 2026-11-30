import { useState } from "react";
import type { Meta, StoryObj } from "@storybook/react";
import { expect, userEvent, within } from "storybook/test";
import { Icon } from "../Icon";

/** `.icon-btn` — bouton rond icône seule. */
function IconBtn({ danger, disabled, name, onClick, label }: {
  danger?: boolean; disabled?: boolean; name: string; onClick?: () => void; label: string;
}) {
  return <button className={`icon-btn${danger ? " danger" : ""}`} disabled={disabled} aria-label={label} title={label} onClick={onClick}><Icon name={name} size={18} /></button>;
}

/** `.seg` — contrôle segmenté (ex. onglets de la modale « Ajouter une source »). */
function Seg({ options, initial }: { options: string[]; initial: number }) {
  const [active, setActive] = useState(initial);
  return (
    <div className="seg" role="tablist">
      {options.map((o, i) => (
        <button key={o} role="tab" aria-selected={i === active} className={`seg-btn${i === active ? " active" : ""}`} onClick={() => setActive(i)}>{o}</button>
      ))}
    </div>
  );
}

const meta = {
  title: "1. Composants/IconButton & Seg",
  component: IconBtn,
  args: { name: "dots", label: "Plus d'actions" },
} satisfies Meta<typeof IconBtn>;
export default meta;
type Story = StoryObj<typeof meta>;

export const IconeSimple: Story = {};
export const Danger: Story = { args: { danger: true, name: "trash", label: "Supprimer" } };
export const Desactive: Story = { args: { disabled: true, name: "refresh", label: "Actualiser" } };

export const SegPlein: Story = {
  render: () => (
    <Seg options={["Local", "Réseau (SMB/NFS)", "UPnP/DLNA", "Radio", "Podcast", "Jamendo", "Archive.org", "Deezer", "Qobuz", "Spotify", "Tidal", "YouTube", "Dossier…"]} initial={0} />
  ),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const tab = canvas.getByRole("tab", { name: "Jamendo" });
    await userEvent.click(tab);
    await expect(tab).toHaveAttribute("aria-selected", "true");
  },
};

export const SegAvecIcones: Story = {
  render: () => (
    <div className="seg">
      <button className="seg-btn icon active" aria-label="Grille"><Icon name="grid" size={16} /></button>
      <button className="seg-btn icon" aria-label="Liste"><Icon name="list" size={16} /></button>
      <button className="seg-btn icon" disabled aria-label="Menu"><Icon name="menu" size={16} /></button>
    </div>
  ),
};
