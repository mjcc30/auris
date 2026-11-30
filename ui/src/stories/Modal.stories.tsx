import { useState } from "react";
import type { Meta, StoryObj } from "@storybook/react";
import { expect, userEvent, within } from "storybook/test";
import { Icon } from "../Icon";

/** Modale `.modal-bg` + `.modal` (ex. « Ajouter une source », #151). */
function ModalDemo({ withError }: { withError?: boolean }) {
  const [open, setOpen] = useState(true);
  return (
    <div>
      <button className="btn" onClick={() => setOpen(true)}>Ouvrir la modale</button>
      {open && (
        <div className="modal-bg" onClick={() => setOpen(false)}>
          <div className="modal" role="dialog" aria-modal="true" aria-label="Ajouter une source" onClick={(e) => e.stopPropagation()}>
            <div className="modal-head">
              <h2>Ajouter une source</h2>
              <button className="icon-btn" aria-label="Fermer" onClick={() => setOpen(false)}><Icon name="close" size={18} /></button>
            </div>
            {withError && <div className="form-error">SMB : connexion impossible à 192.168.50.129:445 — vérifiez l'hôte et le partage.</div>}
            <label>Nom de la source<input type="text" placeholder="NAS — FLAC" /></label>
            <label>Hôte<input type="text" placeholder="192.168.50.129" /></label>
            <div className="modal-foot">
              <button className="btn ghost" onClick={() => setOpen(false)}>Annuler</button>
              <button className="btn" onClick={() => setOpen(false)}>Ajouter</button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

const meta = {
  title: "1. Composants/Modale",
  component: ModalDemo,
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof ModalDemo>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Simple: Story = {};
export const AvecErreur: Story = { args: { withError: true } };

/** Test d'interaction : « Annuler » ferme la modale. */
export const Fermeture: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(canvas.getByRole("button", { name: "Annuler" }));
    await expect(canvas.queryByRole("dialog")).not.toBeInTheDocument();
  },
};
