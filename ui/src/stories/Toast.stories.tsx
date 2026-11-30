import type { Meta, StoryObj } from "@storybook/react";
import { Icon } from "../Icon";

/** Toast `.toast` — feedback immédiat en bas à droite, au-dessus du lecteur. */
function ToastDemo({ kind, msg }: { kind: "ok" | "error" | "info"; msg: string }) {
  const border = kind === "error" ? "var(--error)" : kind === "info" ? "var(--text-dim)" : "var(--accent)";
  return (
    <div style={{ position: "relative", height: 220 }}>
      <div className="toast" style={{ borderLeftColor: border }} role="status">
        {kind === "error" && <Icon name="close" size={14} />} {msg}
      </div>
    </div>
  );
}

const meta = {
  title: "1. Composants/Toast",
  component: ToastDemo,
  args: { kind: "ok", msg: "Source « NAS — FLAC » ajoutée — scan terminé : 1 234 titres." },
} satisfies Meta<typeof ToastDemo>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Succes: Story = {};
export const Erreur: Story = { args: { kind: "error", msg: "Échec du scan : hôte injoignable 192.168.50.129:445" } };
export const Info: Story = { args: { kind: "info", msg: "Mise à jour disponible : v0.9.0-beta" } };
