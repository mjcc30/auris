import { useEffect, useState } from "react";
import { api, fmtTime, type MatchCandidate, type Source, type Track } from "../api";
import { Icon } from "../Icon";
import { t } from "../i18n";
import { formatDurationGap, hasChosenCopy } from "../spotifyMatch";
import { copyIconName, copyPageUrl } from "../sources";
import { ContextMenu } from "./ContextMenu";

/// #832 : menu « Choisir une autre vidéo » d'un titre Spotify de la file.
/// Liste les copies candidates (source, titre, durée, écart de durée) ; le choix
/// est mémorisé via PUT /api/spotify/match, « Oublier ce choix » via DELETE.
export function SpotifyMatchMenu({ track, x, y, onClose, act }: {
  track: Track;
  x: number;
  y: number;
  onClose: () => void;
  act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>;
}) {
  const [candidates, setCandidates] = useState<MatchCandidate[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  // #870 : kinds des sources, pour l'icône de marque et la page web de chaque copie
  const [sources, setSources] = useState<Source[]>([]);
  useEffect(() => { api.sources().then(setSources).catch(() => {}); }, []);
  useEffect(() => {
    let dead = false;
    api.spotifyCandidates(track.uri)
      .then((c) => { if (!dead) setCandidates(c); })
      .catch((e) => { if (!dead) setError(e instanceof Error ? e.message : String(e)); });
    return () => { dead = true; };
  }, [track.uri]);
  return (
    <ContextMenu x={x} y={y} title={t("Choisir une autre vidéo")} onClose={onClose}>
      {error && <div className="ctx-item">{error}</div>}
      {!error && candidates === null && <div className="ctx-item">{t("Recherche de copies…")}</div>}
      {candidates !== null && candidates.length === 0 && (
        <div className="ctx-item">{t("Aucune copie trouvée sur vos sources")}</div>
      )}
      {candidates?.map((c) => {
        const meta = [
          c.source_name,
          c.title,
          c.duration_secs != null ? fmtTime(c.duration_secs) : "—",
          formatDurationGap(c.duration_gap_secs),
        ].filter(Boolean).join(" · ");
        // #870 : page web de la copie (YouTube watch, item archive.org…)
        const kind = sources.find((s) => s.id === c.source_id)?.kind;
        const pageUrl = copyPageUrl(c.uri, kind);
        return (
          <div key={c.uri} className="ctx-item" style={{ whiteSpace: "nowrap" }} onClick={() => {
            act(() => api.spotifyMatch(track.uri, c.uri), t("Copie « {title} » mémorisée pour ce titre", { title: c.title }));
            onClose();
          }}>
            <Icon name="video" size={16} /> {meta}
            {c.chosen && <span className="badge" style={{ marginLeft: 6 }}>{t("choisie")}</span>}
            {pageUrl && (
              <button type="button" className="icon-btn" style={{ marginLeft: "auto" }}
                title={t("Ouvrir la copie dans un onglet")} aria-label={t("Ouvrir la copie dans un onglet")}
                onClick={(ev) => { ev.stopPropagation(); window.open(pageUrl, "_blank", "noopener"); }}>
                <Icon name={copyIconName(kind)} size={16} />
              </button>
            )}
          </div>
        );
      })}
      {candidates !== null && hasChosenCopy(candidates) && (
        <div className="ctx-item" style={{ whiteSpace: "nowrap" }} onClick={() => {
          act(() => api.spotifyForgetMatch(track.uri), t("Choix oublié pour ce titre"));
          onClose();
        }}>
          <Icon name="close" size={16} /> {t("Oublier ce choix")}
        </div>
      )}
    </ContextMenu>
  );
}
