import { Icon } from "../Icon";
import { t } from "../i18n";

export function FavHeart({ on, onToggle, title }: { on: boolean; onToggle: () => void; title?: string }) {
  return (
    <button
      className={`fav-heart${on ? " on" : ""}`}
      title={title ?? (on ? t("Retirer des favoris") : t("Ajouter aux favoris"))}
      onClick={(e) => { e.stopPropagation(); e.preventDefault(); onToggle(); }}
    >
      <Icon name="heart" size={16} filled={on} />
    </button>
  );
}

/// Bouton épingle (#70) : `on` = épinglé. Le clic ne propage pas.
export function PinButton({ on, onToggle }: { on: boolean; onToggle: () => void }) {
  return (
    <button
      className={`fav-heart pin-btn${on ? " on" : ""}`}
      title={on ? t("Retirer des épingles") : t("Épingler")}
      onClick={(e) => { e.stopPropagation(); e.preventDefault(); onToggle(); }}
    >
      <Icon name="pin" size={14} filled={on} />
    </button>
  );
}
