import type { Meta, StoryObj } from "@storybook/react";
import { EmptyState } from "../components/EmptyState";

const meta = {
  title: "1. Composants/EmptyState",
  component: EmptyState,
  args: { icon: "heart", title: "Aucun favori", desc: "Touchez le cœur d'un morceau pour le retrouver ici." },
} satisfies Meta<typeof EmptyState>;
export default meta;
type Story = StoryObj<typeof meta>;

export const SansActions: Story = {};

export const AvecActions: Story = {
  args: {
    icon: "search",
    title: "Aucun résultat",
    desc: "Essayez un autre terme ou parcourez la bibliothèque.",
    actions: (
      <>
        <button className="btn">Parcourir</button>
        <button className="btn ghost">Effacer la recherche</button>
      </>
    ),
  },
};

export const TitreLong: Story = {
  args: {
    icon: "folder",
    title: "Ce dossier ne contient aucun fichier audio reconnu (FLAC, MP3, OGG, M4A, WAV, DSD…)",
  },
};
