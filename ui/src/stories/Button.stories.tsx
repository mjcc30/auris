import type { Meta, StoryObj } from "@storybook/react";
import { expect, fn, userEvent, within } from "storybook/test";

/** Bouton du design system — classe `.btn` de styles.css (variantes : ghost, sm, danger). */
function Btn({ variant, sm, disabled, busy, onClick, children }: {
  variant?: "ghost" | "danger"; sm?: boolean; disabled?: boolean; busy?: boolean;
  onClick?: () => void; children: React.ReactNode;
}) {
  const cls = ["btn", variant, sm ? "sm" : "", busy ? "busy" : ""].filter(Boolean).join(" ");
  return (
    <button className={cls} disabled={disabled || busy} aria-busy={busy || undefined} onClick={onClick}>
      {busy && <span className="spin" style={{ width: 14, height: 14, border: "2px solid currentColor", borderTopColor: "transparent", borderRadius: "50%" }} />}
      {children}
    </button>
  );
}

const meta = {
  title: "1. Composants/Button",
  component: Btn,
  args: { onClick: fn() },
  argTypes: {
    variant: { control: "select", options: [undefined, "ghost", "danger"] },
    sm: { control: "boolean" },
    disabled: { control: "boolean" },
    busy: { control: "boolean" },
  },
} satisfies Meta<typeof Btn>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Primaire: Story = { args: { children: "Lire" } };

export const Ghost: Story = { args: { variant: "ghost", children: "Annuler" } };

export const Danger: Story = { args: { variant: "danger", children: "Supprimer la source" } };

export const Petit: Story = { args: { sm: true, children: "Ajouter" } };

export const Desactive: Story = { args: { disabled: true, children: "Indisponible" } };

export const Chargement: Story = { args: { busy: true, children: "Scan en cours…" } };

export const Tous: Story = {
  args: { children: "Lire" },
  render: (args) => (
    <div style={{ display: "flex", gap: 12, alignItems: "center", flexWrap: "wrap" }}>
      <Btn {...args} variant={undefined}>Lire</Btn>
      <Btn {...args} variant="ghost">Annuler</Btn>
      <Btn {...args} variant="danger">Supprimer</Btn>
      <Btn {...args} sm>Ajouter</Btn>
      <Btn {...args} disabled>Indisponible</Btn>
      <Btn {...args} busy>Scan…</Btn>
    </div>
  ),
};

/** Test d'interaction : le clic déclenche bien l'action. */
export const Clic: Story = {
  args: { children: "Cliquez-moi" },
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(canvas.getByRole("button", { name: "Cliquez-moi" }));
    await expect(args.onClick).toHaveBeenCalledTimes(1);
  },
};
