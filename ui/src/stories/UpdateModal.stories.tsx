import { useState } from "react";

import type { Meta, StoryObj } from "@storybook/react";

import { expect, userEvent, within } from "storybook/test";

import type { UpdateInfo } from "../api";
import { UpdateModal, type UpdatePhase } from "../components/UpdateModal";

// #496 — modale « Avis de mise à jour » façon Readest (composant UpdateModal).
// `refreshOnOpen` est false ici : aucun appel API au montage.

const INFO_DISPO: UpdateInfo = {
  current_version: "0.9.0",
  latest_version: "0.10.0",
  update_available: true,
  release_url: "https://github.com/mjcc30/auris/releases/tag/v0.10.0",
  checked_at: 1767000000,
  channel: "stable",
  notes: [
    "## What's Changed",
    "* fix(ui): player bar mobile by @mjcc30 in https://github.com/mjcc30/auris/pull/471",
    "* feat(core): nouveau moteur de recherche",
    "",
    "**Full Changelog**: https://github.com/mjcc30/auris/compare/v0.9.0...v0.10.0",
  ].join("\n"),
  published_at: "2026-12-12T10:00:00Z",
};

const INFO_A_JOUR: UpdateInfo = {
  current_version: "0.10.0",
  latest_version: "0.10.0",
  update_available: false,
  release_url: null,
  checked_at: 1767000000,
  channel: "stable",
};

function UpdateModalDemo({ info, phase }: { info: UpdateInfo; phase?: UpdatePhase }) {
  const [open, setOpen] = useState(true);
  return (
    <div>
      <button className="btn" onClick={() => setOpen(true)}>Ouvrir l'avis</button>
      {open && (
        <UpdateModal initialInfo={info} initialPhase={phase ?? "ready"} onClose={() => setOpen(false)} say={() => {}} />
      )}
    </div>
  );
}

const meta = {
  title: "1. Composants/Avis de mise à jour",
  component: UpdateModalDemo,
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof UpdateModalDemo>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Disponible: Story = { args: { info: INFO_DISPO } };

/** Test d'interaction : « Plus tard » ferme l'avis. */
export const FermeturePlusTard: Story = {
  args: { info: INFO_DISPO },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const dlg = canvas.getByRole("dialog", { name: "Avis de mise à jour" });
    await expect(dlg).toBeVisible();
    const txt = dlg.textContent ?? "";
    expect(txt).toMatch(/Auris v0\.10\.0 est disponible/);
    expect(txt).toMatch(/v0\.10\.0 \(/); // en-tête du journal : version + date
    await expect(canvas.getByRole("button", { name: /Télécharger et installer/ })).toBeVisible();
    // le journal des modifications rend les puces en liste
    const items = canvas.getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(items[0].textContent ?? "").toMatch(/fix\(ui\): player bar mobile/);
    await userEvent.click(canvas.getByRole("button", { name: "Plus tard" }));
    await expect(canvas.queryByRole("dialog")).not.toBeInTheDocument();
  },
};

export const Installation: Story = { args: { info: INFO_DISPO, phase: "installing" } };

export const Installee: Story = { args: { info: INFO_DISPO, phase: "installed" } };

export const DejaAJour: Story = { args: { info: INFO_A_JOUR } };
