import { Icon } from "../Icon";
import { api, fmtBytes, type BrowseEntry, type CopyReport, type Playlist, type Source, type UpnpDevice } from "../api";
import { t } from "../i18n";
import { fmtFormat } from "../player";
import { kindIconName, kindLabel } from "../sources";
import { useEffect, useState } from "react";

type MenuState = { x: number; y: number; entry: BrowseEntry } | null;

/// Pochette d'un dossier (Parcourir): image du dossier (cover.jpg...) ou
/// pochette embarquee du premier fichier audio; repli sur l'icone si 404.
export function CoverImg({ uri, icon, size = 44 }: { uri: string; icon: string; size?: number }) {
  const [err, setErr] = useState(false);
  if (err) return <Icon name={icon} size={size} />;
  return <img src={`/api/browse/cover?uri=${encodeURIComponent(uri)}`} alt="" loading="lazy" onError={() => setErr(true)} />;
}

/// Un segment de chemin de parcours : on navigue par URI (les object_id UPnP
/// contiennent des '/', on ne peut pas reconstruire l'URI depuis les noms).
type BrowseSeg = { name: string; uri: string };

export function Browse({ sources, src, upnpDevs, playUri, act, say }: { sources: Source[]; src: string | null; upnpDevs: UpnpDevice[]; playUri: (u: string, title?: string) => void; act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>; say: (m: string) => void }) {
  const [path, setPath] = useState<BrowseSeg[]>([]);
  const [entries, setEntries] = useState<BrowseEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [grid, setGrid] = useState(true);
  const [menu, setMenu] = useState<MenuState>(null);
  const [menuSub, setMenuSub] = useState<null | "playlists">(null);
  const [playlists, setPlaylists] = useState<Playlist[]>([]);
  const [copyTarget, setCopyTarget] = useState<BrowseEntry | null>(null);
  const id = src ?? sources[0]?.id ?? null;
  // Racine « upnp://<location>/0 » (serveur découvert, #11) ou source configurée.
  const isUpnp = !!id && id.startsWith("upnp://");
  const rootUri = id ? (isUpnp ? id : `src://${id}/`) : null;
  const curUri = path.length > 0 ? path[path.length - 1].uri : rootUri ?? "";

  useEffect(() => { setPath([]); }, [id]);
  useEffect(() => {
    if (!rootUri) return;
    setLoading(true);
    api.browse(curUri).then(setEntries).catch((e) => say(e instanceof Error ? e.message : String(e))).finally(() => setLoading(false));
    setMenu(null);
    setMenuSub(null);
  }, [id, curUri, say]);

  if (!id || !rootUri) return <div className="empty">Aucune source configurée — ajoutez-en une dans « Sources &amp; réglages ».</div>;
  const source = sources.find((s) => s.id === id);
  const upnpDev = upnpDevs.find((d) => id.startsWith(`upnp://${d.location}`));
  const rootName = source?.name ?? upnpDev?.friendly_name ?? t("UPnP/DLNA");

  // Un clic simple ouvre un dossier ou lance un fichier audio (plus de double clic).
  const openEntry = (e: BrowseEntry) => {
    if (e.is_dir) setPath([...path, { name: e.name, uri: e.uri }]);
    else if (e.is_audio) playUri(e.uri, e.name);
  };

  const openMenu = (e: React.MouseEvent, entry: BrowseEntry) => {
    e.preventDefault();
    e.stopPropagation();
    setMenu({ x: e.clientX, y: e.clientY, entry });
    setMenuSub(null);
  };

  const closeMenu = () => { setMenu(null); setMenuSub(null); };

  // « Ajouter à une playlist » : sous-menu listant les playlists existantes.
  const openPlaylistsSub = async (entry: BrowseEntry) => {
    setMenuSub("playlists");
    try { setPlaylists(await api.playlists()); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
    void entry;
  };

  const addEntryToPlaylist = async (pid: string, pname: string, entry: BrowseEntry) => {
    try {
      const r = await api.playlistAdd(pid, entry.uri);
      say(`Ajouté à « ${pname} » (${r.added} piste${r.added > 1 ? "s" : ""})`);
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    closeMenu();
  };

  const createPlaylistFromEntry = async (entry: BrowseEntry) => {
    const name = window.prompt("Nom de la nouvelle liste de lecture :");
    if (!name || !name.trim()) return;
    try {
      // créé la playlist à partir de l'uri, puis on recharge la liste
      await api.addPlaylist(name.trim(), undefined, entry.uri);
      say(`Liste « ${name.trim()} » créée`);
      setPlaylists(await api.playlists());
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
  };

  return (
    <div>
      <div className="toolbar">
        <div className="crumb">
          <button className="crumb-btn" onClick={() => setPath(path.slice(0, -1))} disabled={path.length === 0} title="Dossier précédent"><Icon name="back" size={16} /></button>
          <button className="crumb-btn" onClick={() => setPath([])} title="Racine de la source"><Icon name="home" size={16} /></button>
          {path.map((p, i) => (
            <span key={i}>
              <span className="crumb-sep">/</span>
              <button className="crumb-btn" onClick={() => setPath(path.slice(0, i + 1))}>{p.name}</button>
            </span>
          ))}
        </div>
        <div className="spacer" />
        <button className="btn ghost sm" onClick={() => act(() => api.play(curUri), "Lecture du dossier…")} title="Lire tout le dossier"><Icon name="play" size={14} filled /> Tout lire</button>
        <button className="btn ghost sm" onClick={() => act(() => api.queueAdd(curUri), "Ajouté à la file d'attente")} title="Ajouter tout le dossier à la file"><Icon name="plus" size={14} /> File</button>
        <div className="seg">
          <button className={`seg-btn icon ${grid ? "active" : ""}`} onClick={() => setGrid(true)} title="Grille"><Icon name="grid" size={16} /></button>
          <button className={`seg-btn icon ${!grid ? "active" : ""}`} onClick={() => setGrid(false)} title="Liste"><Icon name="list" size={16} /></button>
        </div>
      </div>
      <h1><Icon name={source ? kindIconName(source.kind) : "server"} size={28} /> {rootName}{path.length > 0 && <span className="crumb-sep"> — {path.map((p) => p.name).join(" / ")}</span>}</h1>
      {loading && <div className="empty">Chargement…</div>}
      {!loading && grid && (
        <div className="grid">
          {entries.map((e) => (
            <div key={e.uri} className="card" onClick={() => openEntry(e)}
              onContextMenu={(ev) => openMenu(ev, e)} title={e.name}>
              <div className="cover">{e.is_dir ? <CoverImg uri={e.uri} icon="folder" /> : <Icon name="note" size={44} />}</div>
              <div className="t">{e.name}</div>
              <div className="s">{e.is_dir ? "dossier" : `audio${e.size ? ` · ${fmtBytes(e.size)}` : ""}`}</div>
              <button className="icon-btn card-menu" title="Options" onClick={(ev) => openMenu(ev, e)}><Icon name="dots" size={18} /></button>
            </div>
          ))}
        </div>
      )}
      {!loading && !grid && entries.map((e) => (
        <div key={e.uri} className="browse-row" onClick={() => openEntry(e)} onContextMenu={(ev) => openMenu(ev, e)}>
          <span className="row-ico">{e.is_dir ? <CoverImg uri={e.uri} icon="folder" size={20} /> : <Icon name="note" size={20} />}</span>
          <span className="name">{e.name}</span>
          <span className="meta">{e.is_audio && e.format ? fmtFormat(e.format) : ""}{e.size ? ` · ${fmtBytes(e.size)}` : ""}</span>
          <button className="icon-btn" onClick={(ev) => openMenu(ev, e)}><Icon name="dots" size={18} /></button>
        </div>
      ))}
      {!loading && entries.length === 0 && <div className="empty">Dossier vide.</div>}

      {menu && (
        <>
          <div className="menu-overlay" onClick={closeMenu} onContextMenu={(e) => { e.preventDefault(); closeMenu(); }} />
          <div className="ctx-menu" style={{ left: menu.x, top: menu.y }}>
            <div className="ctx-title">{menu.entry.name}</div>
            {menuSub === "playlists" ? (
              <>
                <div className="ctx-item" onClick={() => setMenuSub(null)}><Icon name="back" size={16} /> Retour</div>
                {playlists.length === 0 && <div className="ctx-item" style={{ color: "var(--text-dim)" }}>Aucune liste de lecture</div>}
                {playlists.map((p) => (
                  <div key={p.id} className="ctx-item" onClick={() => addEntryToPlaylist(p.id, p.name, menu.entry)}>
                    <Icon name="playlist" size={16} /> {p.name}
                  </div>
                ))}
                <div className="ctx-item" onClick={() => createPlaylistFromEntry(menu.entry)}><Icon name="plus" size={16} /> Nouvelle liste…</div>
              </>
            ) : (
              <>
                <div className="ctx-item" onClick={() => { playUri(menu.entry.uri, menu.entry.name); closeMenu(); }}><Icon name="play" size={16} filled /> Lire maintenant</div>
                <div className="ctx-item" onClick={() => { act(() => api.queueAddNext(menu.entry.uri, menu.entry.name), " lira juste après la piste en cours"); closeMenu(); }}><Icon name="next" size={16} /> Lire ensuite</div>
                <div className="ctx-item" onClick={() => { act(() => api.queueAdd(menu.entry.uri, menu.entry.name), "Ajouté à la file d'attente"); closeMenu(); }}><Icon name="plus" size={16} /> Ajouter à la file d'attente</div>
                <div className="ctx-item" onClick={() => { act(async () => { await api.clearQueue(); await api.play(menu.entry.uri, menu.entry.name); }, "File vidée, lecture lancée"); closeMenu(); }}><Icon name="queue" size={16} /> Vider la file et lire</div>
                <div className="ctx-item" onClick={() => openPlaylistsSub(menu.entry)}><Icon name="playlist" size={16} /> Ajouter à une playlist…</div>
                {!isUpnp && (
                  <>
                    <div className="ctx-item" onClick={() => { act(async () => { await api.scan(id); }, "Mise à jour du dossier lancée"); closeMenu(); }}><Icon name="refresh" size={16} /> Mettre à jour le dossier</div>
                    <div className="ctx-item" onClick={() => { window.location.href = api.exportUrl(menu.entry.uri, menu.entry.name.replace(/\.[^.]+$/, "")); closeMenu(); }}><Icon name="download" size={16} /> Télécharger (ZIP)</div>
                    <div className="ctx-item" onClick={() => { setCopyTarget(menu.entry); closeMenu(); }}><Icon name="copy" size={16} /> Copier vers une autre source…</div>
                  </>
                )}
              </>
            )}
          </div>
        </>
      )}

      {copyTarget && (
        <CopyModal entry={copyTarget} sources={sources} currentSrcId={id} onClose={() => setCopyTarget(null)} say={say} />
      )}
    </div>
  );
}

export function CopyModal({ entry, sources, currentSrcId, onClose, say }: { entry: BrowseEntry; sources: Source[]; currentSrcId: string; onClose: () => void; say: (m: string) => void }) {
  const writable = sources.filter((s) => s.enabled && ["local", "usb", "smb"].includes(s.kind) && s.id !== currentSrcId);
  const [dest, setDest] = useState<string>(writable[0]?.id ?? "");
  const [destPath, setDestPath] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    if (!dest) return;
    setBusy(true);
    try {
      const to = `src://${dest}/${destPath.trim().replace(/^\/+|\/+$/g, "")}`;
      const r: CopyReport = await api.copy(entry.uri, to);
      if (r.errors.length > 0) say(`Copie terminée avec ${r.errors.length} erreur(s): ${r.errors[0]}`);
      else say(`Copié : ${r.files} fichier(s), ${fmtBytes(r.bytes)}`);
      onClose();
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(false); }
  };
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal wide" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>Copier « {entry.name} » vers…</h2>
          <button className="icon-btn" onClick={onClose}><Icon name="close" size={20} /></button>
        </div>
        <label>Source destination
          <select value={dest} onChange={(e) => setDest(e.target.value)}>
            {writable.length === 0 && <option value="">aucune source inscriptible</option>}
            {writable.map((s) => <option key={s.id} value={s.id}>{s.name} ({kindLabel(s.kind)})</option>)}
          </select>
        </label>
        <label>Dossier destination (relatif, vide = racine)
          <input type="text" value={destPath} onChange={(e) => setDestPath(e.target.value)} placeholder="ex: import/2026" />
        </label>
        <div className="modal-foot">
          <button className="btn ghost" onClick={onClose}>Annuler</button>
          <button className="btn" disabled={busy || !dest} onClick={submit}>{busy ? "Copie…" : "Copier"}</button>
        </div>
      </div>
    </div>
  );
}

// ---------- Radios web ----------

