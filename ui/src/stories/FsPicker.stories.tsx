import type { Meta, StoryObj } from "@storybook/react";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";
import { api, type FsBrowse } from "../api";
import { FsPicker } from "../components/FsPicker";

// Stub the backend: the static Storybook build has no /api/fs/browse.
const BROWSES: Record<string, FsBrowse> = {
  "": { path: "", parent: null, dirs: [
    { name: "nas", path: "/mnt/nas" },
    { name: "home", path: "/home/mjcc" },
  ], truncated: false },
  "/mnt/nas": { path: "/mnt/nas", parent: "", dirs: [
    { name: "musique", path: "/mnt/nas/musique" },
    { name: "podcasts", path: "/mnt/nas/podcasts" },
  ], truncated: false },
  "/mnt/nas/musique": { path: "/mnt/nas/musique", parent: "/mnt/nas", dirs: [
    { name: "flac", path: "/mnt/nas/musique/flac" },
  ], truncated: true },
  "/mnt/nas/vide": { path: "/mnt/nas/vide", parent: "/mnt/nas", dirs: [], truncated: false },
};

api.fsBrowse = async (p: string): Promise<FsBrowse> => {
  if (p === "/err") throw new Error("chemin introuvable");
  const d = BROWSES[p];
  if (!d) throw new Error(`chemin introuvable: ${p}`);
  return d;
};

const meta = {
  title: "1. Composants/FsPicker",
  component: FsPicker,
  parameters: { layout: "fullscreen" },
  args: { initial: "", onPick: fn(), onClose: fn(), say: fn() },
} satisfies Meta<typeof FsPicker>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Racines: Story = {};

export const Dossier: Story = { args: { initial: "/mnt/nas" } };

export const DossierVide: Story = { args: { initial: "/mnt/nas/vide" } };

/** Invalid initial path: falls back to the roots after the error. */
export const Erreur: Story = {
  args: { initial: "/err" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(canvas.getByRole("button", { name: /nas/ })).toBeInTheDocument());
  },
};

/** Interaction test: clicking a folder row navigates into it. */
export const Navigation: Story = {
  args: { initial: "/mnt/nas" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const row = await canvas.findByRole("button", { name: /musique/ });
    await userEvent.click(row);
    const input = canvas.getByRole("textbox") as HTMLInputElement;
    await waitFor(() => expect(input.value).toBe("/mnt/nas/musique"));
  },
};

/** Interaction test: "Choisir ce dossier" calls onPick with the current path. */
export const Choisir: Story = {
  args: { initial: "/mnt/nas/musique", onPick: fn() },
  play: async ({ canvasElement, args }) => {
    const canvas = within(canvasElement);
    const btn = await canvas.findByRole("button", { name: /Choisir ce dossier/ });
    await userEvent.click(btn);
    await expect(args.onPick).toHaveBeenCalledWith("/mnt/nas/musique");
  },
};
