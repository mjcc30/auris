import { memo, useState } from "react";
import { api, fmtTime, type PlayerState, type Track } from "../api";
import { EmptyState } from "../components/EmptyState";
import { FlowButton } from "../components/FlowButton";
import { SpotifyMatchMenu } from "../components/SpotifyMatchMenu";
import { Icon } from "../Icon";
import { t } from "../i18n";
import { playingProps } from "../nowPlaying";
import { playFromIndex } from "../queue";
import { isSpotifyTrackUri } from "../spotifyLink";
import { cl, titleCellClass } from "../text";
import type { View } from "./types";
import type { Say } from "../components/Toast";

type QueueProps = { state: PlayerState | null; act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>; say: Say; playAll: (t: Track[]) => void; autoMix: boolean; onToggleAutoMix: () => void; /** Flow actif (#120) : bouton à bascule, comme l'accueil (#788). */ flowActive?: boolean; onStopFlow: () => void; /** Navigation inter-vues (état vide #438). */ onNavigate?: (v: View) => void };

/** The clock moves twice a second: thousands of rows are drawn again only when they change (#1023).
 * The callbacks are left out: they do the same thing at every render. */
const sameRows = (a: QueueProps, b: QueueProps) =>
  a.state?.queue === b.state?.queue && a.state?.queue_index === b.state?.queue_index && a.state?.status === b.state?.status
  && a.state?.is_live === b.state?.is_live && a.autoMix === b.autoMix && a.flowActive === b.flowActive;

export const Queue = memo(function Queue({ state, act, say, playAll, autoMix, onToggleAutoMix, flowActive = false, onStopFlow, onNavigate }: QueueProps) {
  const queue = state?.queue ?? [];
  // Nothing is highlighted while stopped (#903).
  const idx = state && state.status !== "stopped" ? state.queue_index : null;
  const [saving, setSaving] = useState(false);
  const [dragIdx, setDragIdx] = useState<number | null>(null);
  // #832 : menu « Choisir une autre vidéo » d'un titre Spotify de la file.
  const [matchMenu, setMatchMenu] = useState<{ track: Track; x: number; y: number } | null>(null);
  const save = async () => {
    const name = window.prompt("Nom de la liste de lecture :", "Ma liste");
    if (!name || !name.trim()) return;
    setSaving(true);
    try {
      await api.addPlaylist(name.trim());
      say(t("Liste « {name} » enregistrée ({count})", { name: name.trim(), count: cl(queue.length, "titre", "titres") }));
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setSaving(false); }
  };
  return (
    <div>
      <div className="toolbar">
        <FlowButton active={flowActive} onStop={onStopFlow} />
        <div className="spacer" />
        <button className={`btn ghost sm${autoMix ? " active" : ""}`} title={t("Mix auto : quand la file se termine, un Instant Mix de la piste en cours la complète automatiquement")} onClick={onToggleAutoMix}>
          <Icon name="shuffle" size={16} /> {t("Mix auto")}
        </button>
        <button className="btn ghost sm" disabled={saving || queue.length === 0} onClick={save}><Icon name="download" size={16} /> Enregistrer</button>
        <button className="btn ghost sm" disabled={queue.length === 0} onClick={() => act(() => api.clearQueue(), "File vidée")}><Icon name="trash" size={16} /> Vider</button>
      </div>
      {queue.length === 0 && <EmptyState icon="queue" title={t("La file d'attente est vide.")} desc={t("Ajoutez des morceaux depuis la bibliothèque, Parcourir ou une recherche.")} actions={onNavigate && <button className="btn" onClick={() => onNavigate("browse")}><Icon name="folder" size={16} /> {t("Parcourir")}</button>} />}
      {queue.length > 0 && (
        <div className="tracks-box"><table className="tracks with-actions with-grip">
          <thead><tr><th className="grip-col"></th><th>#</th><th>Titre</th><th className="hide-sm">Artiste</th><th className="hide-sm col-album">Album</th><th>Durée</th><th></th></tr></thead>
          <tbody>
            {queue.map((row, i) => (
              <tr key={`${row.id}-${i}`} {...playingProps(idx === i, dragIdx === i ? "dragging" : "")} onClick={() => playAll(playFromIndex(queue, i))}
                onDragOver={(e) => { if (dragIdx !== null && dragIdx !== i) e.preventDefault(); }}
                onDrop={(e) => { e.preventDefault(); const from = dragIdx ?? Number(e.dataTransfer.getData("text/plain")); if (Number.isInteger(from) && from !== i && from >= 0 && from < queue.length) act(() => api.moveQueueItem(from, i)); setDragIdx(null); }}
                title={idx === i && state?.is_live ? t("Flux live : la radio remplace la file d'attente (1 entrée) — « Ajouter à la file » existe dans le menu ⋮ de la radio") : undefined}>
                <td className="grip-cell"><span className="grip" draggable role="button" tabIndex={0} aria-label={t("Déplacer dans la file d'attente")} title={t("Déplacer dans la file d'attente")}
                  onDragStart={(e) => { setDragIdx(i); e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", String(i)); }}
                  onDragEnd={() => setDragIdx(null)}
                  onKeyDown={(e) => { if (e.key === "ArrowUp" && i > 0) { e.preventDefault(); act(() => api.moveQueueItem(i, i - 1)); } else if (e.key === "ArrowDown" && i < queue.length - 1) { e.preventDefault(); act(() => api.moveQueueItem(i, i + 1)); } }}
                ><Icon name="grip" size={16} /></span></td>
                <td className="num">{idx === i ? <Icon name="play" size={12} filled /> : i + 1}</td>
                <td className={titleCellClass(row.title)}><span className="cell-line"><span className="cell-name" title={idx === i && state?.is_live ? undefined : row.title}>{row.title}</span>{row.ai_flag === true && <span className="badge ai" style={{ marginLeft: 6 }} title={t("Piste générée par IA (détection heuristique sur le titre)")}>IA</span>}{idx === i && state?.is_live && <span className="pill live" style={{ marginLeft: 8 }}>{t("EN DIRECT")}</span>}</span></td>
                <td className="hide-sm cell-text" title={row.artist || undefined}>{row.artist}</td>
                <td className="hide-sm cell-text col-album" title={row.album || undefined}>{row.album}</td>
                <td className="num-time">{row.duration_secs != null ? fmtTime(row.duration_secs) : "—"}</td>
                <td className="q-actions">
                  {isSpotifyTrackUri(row.uri) && (
                    <button className="icon-btn" aria-label={t("Choisir une autre vidéo")} title={t("Choisir une autre vidéo")}
                      onClick={(e) => { e.stopPropagation(); const r = (e.currentTarget as HTMLElement).getBoundingClientRect(); setMatchMenu({ track: row, x: r.left, y: r.bottom }); }}>
                      <Icon name="video" size={16} />
                    </button>
                  )}
                  <button className="icon-btn" aria-label={t("Monter dans la file d'attente")} title={t("Monter dans la file d'attente")} disabled={i === 0} onClick={(e) => { e.stopPropagation(); act(() => api.moveQueueItem(i, i - 1)); }}><Icon name="up" size={16} /></button>
                  <button className="icon-btn" aria-label={t("Descendre dans la file d'attente")} title={t("Descendre dans la file d'attente")} disabled={i === queue.length - 1} onClick={(e) => { e.stopPropagation(); act(() => api.moveQueueItem(i, i + 1)); }}><Icon name="down" size={16} /></button>
                  <button className="icon-btn" aria-label={t("Retirer de la file d'attente")} title={t("Retirer de la file d'attente")} onClick={(e) => { e.stopPropagation(); act(() => api.removeQueueItem(i)); }}><Icon name="close" size={16} /></button>
                </td>
              </tr>
            ))}
          </tbody>
        </table></div>
      )}
      {matchMenu && (
        <SpotifyMatchMenu track={matchMenu.track} x={matchMenu.x} y={matchMenu.y} onClose={() => setMatchMenu(null)} act={act} />
      )}
    </div>
  );
}, sameRows);
