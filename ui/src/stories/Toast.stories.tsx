import type { Meta, StoryObj } from "@storybook/react";
import { ToastRegion } from "../components/Toast";

/** Toast — feedback immédiat en bas à droite, au-dessus du lecteur ; l'erreur a sa variante (#904). */
function ToastDemo({ error, msg }: { error: boolean; msg: string }) {
  return (
    <div style={{ position: "relative", height: 220 }}>
      <ToastRegion toast={{ message: error ? null : msg, error: error ? msg : null }} />
    </div>
  );
}

const meta = {
  title: "1. Composants/Toast",
  component: ToastDemo,
  args: { error: false, msg: "Source « NAS — FLAC » ajoutée — scan terminé : 1 234 titres." },
} satisfies Meta<typeof ToastDemo>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Succes: Story = {};
export const Erreur: Story = { args: { error: true, msg: "Échec du scan : hôte injoignable 192.0.2.129:445" } };
export const Info: Story = { args: { msg: "Mise à jour disponible : v0.9.0-beta" } };
