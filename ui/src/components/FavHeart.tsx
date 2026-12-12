import { Icon } from "../Icon";
import { t } from "../i18n";

export function FavHeart({ on, onToggle, title }: { on: boolean; onToggle: () => void; title?: string }) {
  return (
    <button
      className={`fav-heart${on ? " on" : ""}`}
      title={title ?? (on ? t("Retirer des favoris") : t("Ajouter aux favoris"))}
      onClick={(e) => { e.stopPropagation(); e.preventDefault(); onToggle(); }}
    >
      <Icon name="heart" size={14} filled={on} />
    </button>
  );
}
