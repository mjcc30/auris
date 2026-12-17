import type { LiveClients, PlayerState } from "../api";
import { Icon } from "../Icon";
import { t } from "../i18n";

/** "Other devices" in the "Play on…" menu (#668): the server's DAC and every
 *  other device with Auris open; picking one moves playback there. */
export function DeviceList({ state, clients, me, onPick }: {
  state: PlayerState | null;
  clients: LiveClients | null;
  me: string;
  /** `null`: the server's DAC. */
  onPick: (clientId: string | null) => void;
}) {
  const others = clients?.clients.filter((c) => c.id !== me) ?? [];
  const dac = state?.output_mode === "local";
  return (
    <>
      <div className="more-sep" />
      <div className="more-label">{t("Autres dispositifs")}</div>
      <button className={`more-item${dac ? " active" : ""}`} onClick={() => onPick(null)}>
        <Icon name="speaker" size={18} /> {t("Sortie du serveur (DAC)")}{dac ? " ✓" : ""}
      </button>
      {others.map((c) => {
        const active = state?.output_mode === "browser" && clients?.target === c.id;
        return (
          <button key={c.id} className={`more-item${active ? " active" : ""}`} onClick={() => onPick(c.id)}>
            <Icon name="devices" size={18} /> {c.name}{active ? " ✓" : ""}
          </button>
        );
      })}
      {clients && others.length === 0 && <div className="more-label">{t("Aucun autre appareil avec Auris ouvert")}</div>}
    </>
  );
}
