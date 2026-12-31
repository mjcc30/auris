import { memo, useEffect, useRef, useState, type RefObject } from "react";
import { flushSync } from "react-dom";
import { api, fmtTime, type FavKind, type Favorites, type Playlist, type Source, type Track } from "../api";
import { createClickGate, type ClickGate } from "../clickGate";
import { Icon } from "../Icon";
import { localeDict, t, type Dict } from "../i18n";
import { playingProps, playingRow, type NowPlaying } from "../nowPlaying";
import { fmtAlbum, fmtFormat } from "../player";
import { sourceBadge } from "../sources";
import { titleCellClass } from "../text";
import { ContextMenu } from "./ContextMenu";
import { FavHeart } from "./FavHeart";
import type { Say } from "./Toast";

type TableProps = { tracks: Track[]; current?: NowPlaying | null; playAll: (t: Track[]) => void; albumCover?: string | null; favs?: Favorites; onToggleFav?: (kind: FavKind, id: string) => void; loading?: boolean; onMove?: (from: number, to: number) => void; sources?: Source[];
  /** The view already loads `tracks` by pages: draw them all. */
  paged?: boolean };

// #1015: a long list is drawn in parts, or it freezes a phone. `tracks` stays
// the whole list: playing, moving and the playing mark work on all of it.
const FIRST_ROWS = 200;
/** A press doubles the rows drawn, up to this many more. */
const MAX_STEP = 1000;

/** Whether most of the rows drawn are still there: a track moved, added or removed. */
function sameList(before: Track[], after: Track[], limit: number): boolean {
  const ids = new Set(after.map((tr) => tr.id));
  const drawn = before.slice(0, limit);
  return drawn.length > 0 && drawn.filter((tr) => ids.has(tr.id)).length * 2 >= drawn.length;
}

export function TrackTable(props: TableProps) {
  const { tracks, current, albumCover, favs, onToggleFav, loading, onMove, sources, paged } = props;
  const [page, setPage] = useState({ tracks, limit: FIRST_ROWS });
  if (page.tracks !== tracks) setPage({ tracks, limit: sameList(page.tracks, tracks, page.limit) ? page.limit : FIRST_ROWS });
  const shown = paged ? tracks.length : Math.min(page.limit, tracks.length);
  const body = useRef<HTMLTableSectionElement>(null);
  const showMore = (button: HTMLButtonElement) => {
    const limit = shown + Math.min(shown, MAX_STEP);
    // The last press removes the button: its focus goes to the row now in its place.
    const refocus = limit >= tracks.length && button === document.activeElement;
    // WebKit moves the scroll back when the button goes: put it back.
    const scroller = button.closest(".content");
    const top = scroller?.scrollTop ?? 0;
    flushSync(() => setPage({ tracks, limit }));
    if (scroller) scroller.scrollTop = top;
    if (refocus) body.current?.rows[shown]?.querySelector<HTMLElement>("button:not(:disabled)")?.focus({ preventScroll: true });
  };
  // #903: the rows are memoized, so that position updates do not redraw them;
  // their handlers read the latest props here.
  const table = useRef(props);
  table.current = { ...props, onMove: onMove && ((from, to) => {
    // A track moved past the last drawn row stays in view.
    if (to >= shown) setPage({ tracks, limit: to + 1 });
    onMove(from, to);
  }) };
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
  const playing = playingRow(tracks.map((tr) => tr.uri), current);
  // A playlist may hold the same track twice: each occurrence needs its own key.
  const seen = new Map<string, number>();
  return (
    <div className="tracks-box"><table className="tracks with-actions">
      <thead><tr><th>#</th><th>Titre</th><th className="hide-sm">Artiste</th><th className="hide-sm col-album">Album</th><th className="hide-sm col-format">Format</th><th>Durée</th><th><span className="sr-only">{t("Options")}</span></th></tr></thead>
      <tbody ref={body}>
        {tracks.slice(0, shown).map((tr, i) => {
          const badge = showSrc ? sourceBadge(tr.source_id, sources!) : null;
          const badgeLabel = badge ? (badge.id === "local" && !sources!.some((s) => s.id === "local") ? t("Dossier local") : badge.name) : "";
          const n = seen.get(tr.id) ?? 0;
          seen.set(tr.id, n + 1);
          return (
            <TrackRow key={n ? `${tr.id}-${n}` : tr.id} tr={tr} i={i} playing={i === playing} last={i === tracks.length - 1}
              cover={i === 0 ? albumCover : null} movable={!!onMove} fav={favs && onToggleFav ? favs.tracks.includes(tr.id) : null}
              badgeIcon={badge?.icon ?? ""} badgeLabel={badgeLabel} table={table} gate={gate} locale={localeDict()} />
          );
        })}
      </tbody>
    </table>
      {shown < tracks.length && (
        <div className="see-more">
          <button className="btn ghost" onClick={(e) => showMore(e.currentTarget)}>
            {t("Voir plus ({n} restantes)", { n: tracks.length - shown })}
          </button>
        </div>
      )}
    </div>
  );
}

type RowProps = {
  tr: Track; i: number; playing: boolean; last: boolean; cover?: string | null; movable: boolean;
  /** null: no favorite button. */
  fav: boolean | null;
  badgeIcon: string; badgeLabel: string; table: RefObject<TableProps>; gate: ClickGate; locale: Dict;
};

const TrackRow = memo(function TrackRow({ tr, i, playing, last, cover, movable, fav, badgeIcon, badgeLabel, table, gate }: RowProps) {
  const move = (to: number) => table.current!.onMove!(i, to);
  return (
    <tr {...playingProps(playing)}
      onClick={() => {
        // The list as clicked: it may change before the gate fires.
        const { tracks, playAll } = table.current!;
        gate.schedule(() => playAll(tracks.slice(i)));
      }}
      onDoubleClick={() => gate.doubleClick(() => window.dispatchEvent(new CustomEvent("auris:queue-add", { detail: { uri: tr.uri, title: tr.title } })))}>
      <td className="num">{cover ? <img src={cover} alt="" style={{ width: 28, height: 28, borderRadius: 4, verticalAlign: "middle" }} /> : i + 1}</td>
      <td className={titleCellClass(tr.title)}><span className="cell-line">{badgeIcon && <span className="src-badge" role="img" title={badgeLabel} aria-label={badgeLabel}><Icon name={badgeIcon} size={14} /></span>}<span className="cell-name" title={tr.title}>{tr.title}</span>{tr.ai_flag === true && <span className="badge ai" style={{ marginLeft: 6 }} title={t("Piste générée par IA (détection heuristique sur le titre)")}>IA</span>}</span></td>
      <td className="hide-sm cell-text" title={tr.artist || undefined}>{tr.artist}</td>
      <td className="hide-sm cell-text col-album" title={tr.album || undefined}>{fmtAlbum(tr.album)}</td>
      <td className="hide-sm col-format">{tr.format ? <span className="badge">{fmtFormat(tr.format)}</span> : "—"}</td>
      <td className="num-time">{tr.duration_secs != null ? fmtTime(tr.duration_secs) : "—"}</td>
      <td className="row-actions" onDoubleClick={(e) => e.stopPropagation()}>
        {movable && (
          <>
            <button className="icon-btn" title={t("Monter")} disabled={i === 0}
              onClick={(e) => { e.stopPropagation(); move(i - 1); }}>
              <span style={{ display: "inline-block", transform: "scaleY(-1)" }}><Icon name="chevron" size={16} /></span>
            </button>
            <button className="icon-btn" title={t("Descendre")} disabled={last}
              onClick={(e) => { e.stopPropagation(); move(i + 1); }}>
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
        {fav !== null && <FavHeart on={fav} onToggle={() => table.current!.onToggleFav!("track", tr.id)} />}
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
});

// ---------- Menu contextuel d'un morceau (#106) ----------

export function TrackMenu({ menu, sub, pls, onClose, onSub, act, say, canDownload }: { menu: { track: Track; x: number; y: number }; sub: null | "playlists"; pls: Playlist[]; onClose: () => void; onSub: (s: null | "playlists") => void; act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>; say: Say; canDownload?: (tr: Track) => boolean }) {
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

