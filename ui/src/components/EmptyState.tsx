import type { ReactNode } from "react";
import { Icon } from "../Icon";

// #438 — état vide façon Nova : icône 48px dans un médaillon + titre +
// description + actions, partagé par Accueil, File d'attente, Listes de
// lecture et Recherche sans résultat. (.empty reste pour le chargement.)
export function EmptyState({ icon, title, desc, actions }: { icon: string; title: ReactNode; desc?: ReactNode; actions?: ReactNode }) {
  return (
    <div className="empty-state">
      <div className="empty-ic"><Icon name={icon} size={48} /></div>
      <div className="empty-title">{title}</div>
      {desc && <div className="empty-desc">{desc}</div>}
      {actions && <div className="empty-actions">{actions}</div>}
    </div>
  );
}
