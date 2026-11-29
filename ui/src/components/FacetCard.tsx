import { FavHeart, PinButton } from "./FavHeart";
import { SmartImg } from "./SmartImg";

export function FacetCard({ coverUrl, fallback, icon, title, sub, round, fav, onToggleFav, pinned, onTogglePin, onClick }: { coverUrl: string | null; fallback?: string | null; icon: string; title: string; sub: string; round?: boolean; fav?: boolean; onToggleFav?: () => void; pinned?: boolean; onTogglePin?: () => void; onClick: () => void }) {
  return (
    <div className={`card${round ? " round" : ""}`} onClick={onClick}>
      <div className="cover"><SmartImg local={coverUrl} fallback={fallback} icon={icon} />
        {onTogglePin && <PinButton on={!!pinned} onToggle={onTogglePin} />}
        {onToggleFav && <FavHeart on={!!fav} onToggle={onToggleFav} />}
      </div>
      <div className="t">{title}</div>
      <div className="s">{sub}</div>
    </div>
  );
}
