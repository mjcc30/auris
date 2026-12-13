import { FavHeart } from "./FavHeart";
import { SmartImg } from "./SmartImg";

export function FacetCard({ coverUrl, fallback, icon, title, sub, round, tile, fav, onToggleFav, dot, onClick }: { coverUrl: string | null; fallback?: string | null; icon: string; title: string; sub: string; round?: boolean; /** #459 : carte source façon Nova (plate, cover pleine largeur). */ tile?: boolean; fav?: boolean; onToggleFav?: () => void; /** Pastille d'état affichée en haut à droite de la cover (ex. santé d'une source, #172). */ dot?: React.ReactNode; onClick: () => void }) {
  return (
    <div className={`card${round ? " round" : ""}${tile ? " src-tile" : ""}`} onClick={onClick}>
      <div className="cover"><SmartImg local={coverUrl} fallback={fallback} icon={icon} />
        {dot}
        {!round && onToggleFav && <FavHeart on={!!fav} onToggle={onToggleFav} />}
      </div>
      <div className="t">{title}</div>
      {/* #507 : carte ronde (artiste) = cœur inline dans le sous-titre, comme Bibliothèque */}
      <div className="s">{round && onToggleFav && <FavHeart on={!!fav} onToggle={onToggleFav} />} {sub}</div>
    </div>
  );
}
