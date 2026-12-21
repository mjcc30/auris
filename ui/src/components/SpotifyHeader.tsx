import { Icon } from "../Icon";
import type { Track } from "../api";
import { t } from "../i18n";
import { spotifyHeaderMeta, spotifyTitle, type SpotifyKind } from "../spotifyLink";
import "../spotify-header.css";

/// #852 : en-tête façon Spotify d'un lien album / playlist / artiste — pochette,
/// type, titre, « artiste · année · N titres », puis « Tout lire » et, quand une
/// source « Spotify (30 s) » est active, l'accès aux extraits (#872).
export function SpotifyHeader({ kind, name, coverUrl, subtitle, year, tracks, playAll, onProbe }: {
  kind: SpotifyKind;
  name: string;
  coverUrl?: string | null;
  subtitle?: string | null;
  year?: number | null;
  tracks: Track[];
  playAll: (ts: Track[]) => void;
  onProbe?: () => void;
}) {
  return (
    <header className="sp-head">
      <div className="sp-cover" aria-hidden="true">
        {coverUrl ? <img src={coverUrl} alt="" referrerPolicy="no-referrer" /> : <Icon name="spotify" size={48} />}
      </div>
      <div className="sp-info">
        <h2>{spotifyTitle(kind, name)}</h2>
        <p className="sp-meta">{spotifyHeaderMeta({ subtitle, year }, tracks.length)}</p>
        <div className="sp-actions">
          <button className="btn sm" disabled={!tracks.length} onClick={() => playAll(tracks)}>
            <Icon name="play" size={14} filled /> {t("Tout lire")}
          </button>
          {onProbe && (
            <button className="btn ghost sm" onClick={onProbe}>
              <Icon name="spotify" size={14} /> {t("Écouter les extraits 30 s")}
            </button>
          )}
        </div>
      </div>
    </header>
  );
}
