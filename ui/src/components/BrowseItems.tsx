// The cards and rows of the Browse view. Memoized (#903): a folder can hold a
// thousand files, and position updates must not redraw them.
import { memo, useState, type MouseEvent, type RefObject } from "react";
import { fmtBytes, type BrowseEntry } from "../api";
import { Icon } from "../Icon";
import { t, type Dict } from "../i18n";
import { playingProps } from "../nowPlaying";
import { fmtFormat } from "../player";
import { LazyImg } from "./SmartImg";

/// Pochette d'un dossier (Parcourir): image du dossier (cover.jpg...) ou
/// pochette embarquee du premier fichier audio; repli sur l'icone si 404.
function CoverImg({ uri, icon, size, ask }: { uri: string; icon: string; size: number; ask: boolean }) {
  const [err, setErr] = useState(false);
  if (!ask || err) return <Icon name={icon} size={size} />;
  return <LazyImg src={`/api/browse/cover?uri=${encodeURIComponent(uri)}`} alt="" onError={() => setErr(true)} />;
}

// #152 : une archive .zip contenant de l'audio est un dossier virtuel.
export const isZipEntry = (e: BrowseEntry) => e.is_dir && /\.zip$/i.test(e.name);

type BrowseItemProps = {
  entry: BrowseEntry;
  playing: boolean;
  /** Root « all sources »: the entries are sources, with their icon, dot and label. */
  allRoot: boolean;
  remoteCovers: boolean;
  /** The source has pictures for its folders too (#1138). */
  folderCovers: boolean;
  icon: string;
  dot: string;
  label: string;
  handlers: RefObject<{ open: (e: BrowseEntry) => void; menu: (ev: MouseEvent, e: BrowseEntry) => void }>;
  locale: Dict;
};

// #430 : tuile Nova — grande icône blanche centrée sur fond --surface-high.
export const BrowseCard = memo(function BrowseCard({ entry: e, playing, allRoot, remoteCovers, folderCovers, icon,dot, label, handlers }: BrowseItemProps) {
  return (
    <div {...playingProps(playing, `card${allRoot ? " src-tile" : ""}`)} onClick={() => handlers.current!.open(e)}
      onContextMenu={(ev) => handlers.current!.menu(ev, e)}>
      <div className="cover">
        {allRoot ? (
          <>
            <span className="tile-ico"><Icon name={icon} size={32} /></span>
            {dot && <span className={`dot ${dot}`} />}
          </>
        ) : e.is_dir ? <CoverImg uri={e.uri} icon="folder" size={32} ask={folderCovers} /> : (
          <>
            {/* #510 : pochette distante aussi pour les pistes/articles (Qobuz…), repli icône */}
            {remoteCovers ? <CoverImg uri={e.uri} icon="note" size={32} ask={folderCovers || e.is_audio} /> :<span className="tile-ico"><Icon name="note" size={32} /></span>}
            {e.is_audio && e.format && <span className="badge fmt-badge">{fmtFormat(e.format)}</span>}
          </>
        )}
      </div>
      <div className="t">{e.name}</div>
      <div className="s">{allRoot ? label : e.is_dir ? (isZipEntry(e) ? "ZIP" : t("dossier")) : e.is_audio ? `audio${e.size ? ` · ${fmtBytes(e.size)}` : ""}` : t("Article")}</div>
      <button className="icon-btn card-menu" title="Options" onClick={(ev) => handlers.current!.menu(ev, e)}><Icon name="dots" size={18} /></button>
    </div>
  );
});

export const BrowseRow = memo(function BrowseRow({ entry: e, playing, allRoot, remoteCovers, folderCovers, icon,dot, label, handlers }: BrowseItemProps) {
  return (
    <div {...playingProps(playing, "browse-row")} onClick={() => handlers.current!.open(e)} onContextMenu={(ev) => handlers.current!.menu(ev, e)}>
      <span className="row-ico">{allRoot ? <Icon name={icon} size={20} /> : e.is_dir ? <CoverImg uri={e.uri} icon="folder" size={20} ask={folderCovers} /> : remoteCovers ? <CoverImg uri={e.uri} icon="note" size={20} ask={folderCovers || e.is_audio} /> :<Icon name="note" size={20} />}</span>
      <span className="name">{e.name}</span>
      <span className="meta">{allRoot ? label : (
        <>
          {e.is_dir && isZipEntry(e) && <span className="badge fmt-badge">ZIP</span>}
          {e.is_audio && e.format && <span className="badge fmt-badge">{fmtFormat(e.format)}</span>}
          {e.size ? fmtBytes(e.size) : ""}
        </>
      )}</span>
      {dot && <span className={`dot ${dot}`} />}
      <button className="icon-btn" onClick={(ev) => handlers.current!.menu(ev, e)}><Icon name="dots" size={18} /></button>
    </div>
  );
});
