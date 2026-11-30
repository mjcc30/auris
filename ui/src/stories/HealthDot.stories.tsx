import type { Meta, StoryObj } from "@storybook/react";
import { Icon } from "../Icon";
import { dotClassOf } from "../sourcehealth";
import type { SourceHealth } from "../api";

/** Pastille de santé `.dot` + ligne source `.src-item` (sidebar). */
function HealthDotRow({ name, icon, enabled, health }: { name: string; icon: string; enabled: boolean; health?: SourceHealth }) {
  const cls = dotClassOf(enabled, health);
  return (
    <div className="src-item">
      <span className="src-name"><Icon name={icon} size={18} /> {name}</span>
      <span className={`dot ${cls}`} />
    </div>
  );
}

const ok: SourceHealth = { source_id: "nas", ok: true, latency_ms: 12, bytes_read: 1024, detail: "", checked_at: 0 };
const down: SourceHealth = { source_id: "nas2", ok: false, latency_ms: null, bytes_read: null, detail: "hôte injoignable 192.168.50.129:445", checked_at: 0 };
const slow: SourceHealth = { source_id: "inet", ok: true, latency_ms: 2400, bytes_read: 0, detail: "", checked_at: 0 };

function HealthDots() {
  return (
    <div className="sources-list" style={{ width: 280 }}>
      <HealthDotRow name="Ma musique (PC)" icon="usb" enabled health={ok} />
      <HealthDotRow name="NAS — FLAC" icon="server" enabled health={down} />
      <HealthDotRow name="Archive.org" icon="link" enabled health={slow} />
      <HealthDotRow name="Jamendo" icon="radio" enabled={false} />
    </div>
  );
}

const meta = { title: "1. Composants/Pastille de santé", component: HealthDots } satisfies Meta<typeof HealthDots>;
export default meta;
type Story = StoryObj<typeof meta>;

export const TousLesEtats: Story = {};
