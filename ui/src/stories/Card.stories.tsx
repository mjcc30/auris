import { useState } from "react";
import type { Meta, StoryObj } from "@storybook/react";
import { expect, userEvent, within } from "storybook/test";
import { FacetCard } from "../components/FacetCard";

const meta = {
  title: "1. Composants/Card (facette)",
  component: FacetCard,
  args: {
    coverUrl: null, fallback: null, icon: "folder", title: "NAS — FLAC", sub: "1 234 titres · 40 h",
    onClick: () => {},
  },
} satisfies Meta<typeof FacetCard>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Simple: Story = {};

export const Ronde: Story = { args: { icon: "note", round: true, title: "Artiste", sub: "87 albums" } };

/** Carte avec favori + épingle (#70) — test d'interaction : le cœur bascule. */
export const FavoriEtEpingle: Story = {
  args: { icon: "server", title: "Media Servers", sub: "2 serveurs", pinned: false, fav: false },
  render: (args) => {
    const [fav, setFav] = useState(false);
    const [pin, setPin] = useState(false);
    return <FacetCard {...args} fav={fav} onToggleFav={() => setFav((v) => !v)} pinned={pin} onTogglePin={() => setPin((v) => !v)} />;
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const heart = canvas.getByTitle(/favoris/);
    await userEvent.click(heart);
    await expect(canvas.getByTitle(/Retirer des favoris/)).toBeInTheDocument();
  },
};

export const Grille: Story = {
  render: () => (
    <div className="grid" style={{ maxWidth: 1000 }}>
      <FacetCard coverUrl={null} icon="heart" title="Favoris" sub="128 titres" onClick={() => {}} />
      <FacetCard coverUrl={null} icon="playlist" title="Playlists" sub="12 listes" onClick={() => {}} />
      <FacetCard coverUrl={null} icon="note" title="Last 100" sub="100 titres" onClick={() => {}} />
      <FacetCard coverUrl={null} icon="folder" title="Music Library" sub="1 234 titres" onClick={() => {}} />
      <FacetCard coverUrl={null} icon="server" title="Media Servers" sub="2 serveurs" onClick={() => {}} />
    </div>
  ),
};
