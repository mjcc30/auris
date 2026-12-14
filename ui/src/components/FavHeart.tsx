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

/// Bouton « Parcourir » (#559) : ouvre le dossier de l'album dans la vue Parcourir.
/// Le clic ne propage pas (la carte ouvre l'album au clic).
export function BrowseBtn({ onClick, title }: { onClick: () => void; title?: string }) {
  return (
    <button
      className="fav-heart browse-btn"
      title={title ?? t("Ouvrir dans Parcourir")}
      onClick={(e) => { e.stopPropagation(); e.preventDefault(); onClick(); }}
    >
      <Icon name="folder" size={14} />
    </button>
  );
}
