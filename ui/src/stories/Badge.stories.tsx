import type { Meta, StoryObj } from "@storybook/react";

/** Badges `.badge` et pastilles `.pill` — métadonnées format & statut. */
function Badges() {
  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}>
        <span className="badge">Navigateur</span>
        <span className="badge ok">OK</span>
        <span className="badge live">EN DIRECT</span>
        <span className="badge ai">IA</span>
        <span className="badge">cpal</span>
        <span className="badge">exclusif 96000 Hz, 24 bits PCM, 2 ch</span>
        <span className="badge">FLAC 24 bits / 96 kHz</span>
      </div>
      <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}>
        <span className="pill ok">96 kHz</span>
        <span className="pill" style={{ color: "var(--hires)", background: "rgba(212,175,55,0.14)" }}>Hi-Res 24/96</span>
        <span className="pill" style={{ color: "var(--dsd)", background: "rgba(233,20,41,0.14)" }}>DSD64</span>
        <span className="pill" style={{ color: "var(--dsd)", background: "rgba(233,20,41,0.14)" }}>DoP</span>
        <span className="pill warn">Avertissement</span>
        <span className="pill live">EN DIRECT</span>
        <span className="pill down">HS</span>
        <span className="pill unknown">Inconnu</span>
      </div>
    </div>
  );
}

const meta = { title: "1. Composants/Badge", component: Badges } satisfies Meta<typeof Badges>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Tous: Story = {};
