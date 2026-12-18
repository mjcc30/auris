import { Icon } from "../Icon";
import { t } from "../i18n";

/// Flow toggle (#120), the same on Home and in the Queue (#788): off it starts
/// the Flow (App listens to `auris:flow`), on it stops it.
export function FlowButton({ active, onStop }: { active: boolean; onStop: () => void }) {
  return (
    <button className={`btn ghost sm${active ? " active" : ""}`} aria-pressed={active}
      title={active ? t("Arrêter le Flow") : t("Flow : file infinie depuis vos favoris et votre historique, qui pénalise les skips — jamais démarrée automatiquement")}
      onClick={() => (active ? onStop() : window.dispatchEvent(new CustomEvent("auris:flow")))}>
      <Icon name="wave" size={16} /> {t("Flow")}
    </button>
  );
}
