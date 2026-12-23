import { useEffect, useRef } from "react";
import { api, fmtTime, type FavKind, type Favorites, type Playlist, type Source, type Track } from "../api";
import { createClickGate, type ClickGate } from "../clickGate";
import { Icon } from "../Icon";
import { t } from "../i18n";
import { fmtAlbum, fmtFormat } from "../player";
import { sourceBadge } from "../sources";
import { titleCellClass } from "../text";
import { ContextMenu } from "./ContextMenu";
import { FavHeart } from "./FavHeart";

export function TrackTable({ tracks, current, playAll, albumCover, favs, onToggleFav, loading, onMove, sources }: { tracks: Track[]; current?: string | null; playAll: (t: Track[]) => void; albumCover?: string | null; favs?: Favorites; onToggleFav?: (kind: FavKind, id: string) => void; loading?: boolean; onMove?: (from: number, to: number) => void; sources?: Source[] }) {
  // #832 : arbitrage simple/double clic. Le double-clic AJOUTE le titre à la
  // file (event « auris:queue-add » traité par App) sans écraser la file ;
  // le simple clic garde « lire à partir de ce titre ».
  const gateRef = useRef<ClickGate | null>(null);
  if (gateRef.current === null) gateRef.current = createClickGate();
  const gate = gateRef.current;
  useEffect(() => () => gate.cancel(), [gate]);
  if (loading) return <div className="empty">{t("Chargement…")}</div>;
  if (tracks.length === 0) return <div className="empty">Aucun titre.</div>;
  const showSrc = (sources?.length ?? 0) > 1;
  return (
    <div className="tracks-box"><table className="tracks">
      <thead><tr><th>#</th><th>Titre</th><th className="hide-sm">Artiste</th><th className="hide-sm col-album">Album</th><th className="hide-sm col-format">Format</th><th>Durée</th><th><span className="sr-only">{t("Options")}</span></th></tr></thead>
      <tbody>
        {tracks.map((tr, i) => {
          const badge = showSrc ? sourceBadge(tr.source_id, sources!) : null;
          const badgeLabel = badge ? (badge.id === "local" && !sources!.some((s) => s.id === "local") ? t("Dossier local") : badge.name) : "";
          return (
          <tr key={tr.id} className={current === tr.id ? "playing" : ""}
            onClick={() => gate.schedule(() => playAll(tracks.slice(i)))}
            onDoubleClick={() => gate.doubleClick(() => window.dispatchEvent(new CustomEvent("auris:queue-add", { detail: { uri: tr.uri, title: tr.title } })))}>
            <td className="num">{albumCover && i === 0 ? <img src={albumCover} alt="" style={{ width: 28, height: 28, borderRadius: 4, verticalAlign: "middle" }} /> : i + 1}</td>
            <td className={titleCellClass(tr.title)}><span className="cell-line">{badge && <span className="src-badge" role="img" title={badgeLabel} aria-label={badgeLabel}><Icon name={badge.icon} size={14} /></span>}<span className="cell-name" title={tr.title}>{tr.title}</span>{tr.ai_flag === true && <span className="badge ai" style={{ marginLeft: 6 }} title={t("Piste générée par IA (détection heuristique sur le titre)")}>IA</span>}</span></td>
            <td className="hide-sm cell-text" title={tr.artist || undefined}>{tr.artist}</td>
            <td className="hide-sm cell-text col-album" title={tr.album || undefined}>{fmtAlbum(tr.album)}</td>
            <td className="hide-sm col-format">{tr.format ? <span className="badge">{fmtFormat(tr.format)}</span> : "—"}</td>
            <td className="num-time">{tr.duration_secs != null ? fmtTime(tr.duration_secs) : "—"}</td>
            <td className="row-actions" onDoubleClick={(e) => e.stopPropagation()}>
              {onMove && (
                <>
                  <button className="icon-btn" title={t("Monter")} disabled={i === 0}
                    onClick={(e) => { e.stopPropagation(); onMove(i, i - 1); }}>
                    <span style={{ display: "inline-block", transform: "scaleY(-1)" }}><Icon name="chevron" size={16} /></span>
                  </button>
                  <button className="icon-btn" title={t("Descendre")} disabled={i === tracks.length - 1}
                    onClick={(e) => { e.stopPropagation(); onMove(i, i + 1); }}>
                    <Icon name="chevron" size={16} />
                  </button>
                </>
              )}
              <button className="icon-btn" title={t("Instant Mix depuis ce morceau")}
                onClick={(e) => { e.stopPropagation(); window.dispatchEvent(new CustomEvent("auris:mix", { detail: { kind: "track", id: tr.id } })); }}>
                <Icon name="shuffle" size={16} />
              </button>
              {tr.artist && (
                <button className="icon-btn" title={t("Lancer une radio basée sur {artist}", { artist: tr.artist })}
                  onClick={(e) => { e.stopPropagation(); window.dispatchEvent(new CustomEvent("auris:artist-radio", { detail: tr.artist })); }}>
                  <Icon name="radio" size={16} />
                </button>
              )}
              {favs && onToggleFav && <FavHeart on={favs.tracks.includes(tr.id)} onToggle={() => onToggleFav("track", tr.id)} />}
              <button className="icon-btn" title={t("Options du morceau")}
                onClick={(e) => {
                  e.stopPropagation();
                  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
                  window.dispatchEvent(new CustomEvent("auris:track-menu", { detail: { track: tr, x: r.left, y: r.bottom } }));
                }}>
                <Icon name="dots" size={16} />
              </button>
            </td>
          </tr>
          );
        })}
      </tbody>
    </table></div>
  );
}

// ---------- Menu contextuel d'un morceau (#106) ----------

export function TrackMenu({ menu, sub, pls, onClose, onSub, act, say, canDownload }: { menu: { track: Track; x: number; y: number }; sub: null | "playlists"; pls: Playlist[]; onClose: () => void; onSub: (s: null | "playlists") => void; act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>; say: (m: string) => void; canDownload?: (tr: Track) => boolean }) {
  const tr = menu.track;
  return (
    <ContextMenu x={menu.x} y={menu.y} title={tr.title} onClose={onClose}>
      {sub === "playlists" ? (
          <>
            <div className="ctx-item" onClick={() => onSub(null)}><Icon name="back" size={16} /> {t("Retour")}</div>
            {pls.map((p) => (
              <div key={p.id} className="ctx-item" onClick={() => {
                act(async () => {
                  const r = await api.playlistAdd(p.id, tr.uri);
                  say(t("« {title} » ajouté à « {name} » ({count} piste)", { title: tr.title, name: p.name, count: r.added }));
                });
                onClose();
              }}>
                <Icon name="playlist" size={16} /> {p.name}
              </div>
            ))}
            <div className="ctx-item" onClick={() => {
              const name = window.prompt(t("Nom de la nouvelle liste :"), tr.title);
              if (!name || !name.trim()) return;
              act(async () => {
                await api.addPlaylist(name.trim(), undefined, tr.uri);
                say(t("Liste « {name} » créée avec ce morceau", { name: name.trim() }));
              });
              onClose();
            }}>
              <Icon name="plus" size={16} /> {t("Nouvelle liste avec ce morceau…")}
            </div>
          </>
        ) : (
          <>
            <div className="ctx-item" onClick={() => { act(() => api.playTrack(tr.id)); onClose(); }}><Icon name="play" size={16} filled /> {t("Lire maintenant")}</div>
            <div className="ctx-item" onClick={() => { act(() => api.queueAddNext(tr.uri, tr.title), t("« {title} » lira juste après la piste en cours", { title: tr.title })); onClose(); }}><Icon name="next" size={16} /> {t("Lire ensuite")}</div>
            <div className="ctx-item" onClick={() => { act(() => api.queueAdd(tr.uri, tr.title), t("« {title} » ajouté à la file d'attente", { title: tr.title })); onClose(); }}><Icon name="plus" size={16} /> {t("Ajouter à la file d'attente")}</div>
            <div className="ctx-item" onClick={() => { window.dispatchEvent(new CustomEvent("auris:mix", { detail: { kind: "track", id: tr.id } })); onClose(); }}><Icon name="shuffle" size={16} /> {t("Instant Mix depuis ce morceau")}</div>
            <div className="ctx-item" onClick={() => onSub("playlists")}><Icon name="playlist" size={16} /> {t("Ajouter à une playlist…")}</div>
            {canDownload?.(tr) && (
              <div className="ctx-item" onClick={() => {
                act(() => api.downloadEnqueue(tr.uri), t("Téléchargement lancé : « {title} »", { title: tr.title }));
                onClose();
              }}>
                <Icon name="download" size={16} /> {t("Télécharger hors-ligne")}
              </div>
            )}
          </>
        )}
    </ContextMenu>
  );
}

// ---------- Parcourir ----------

