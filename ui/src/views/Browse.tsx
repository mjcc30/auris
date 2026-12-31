import { Icon } from "../Icon";
import { api, fmtBytes, type BrowseEntry, type CopyReport, type Playlist, type Source, type SourceHealth, type UpnpDevice } from "../api";
import { ArchiveItemActions } from "../components/ArchiveItemActions";
import { BrowseCard, BrowseRow, isZipEntry } from "../components/BrowseItems";
import { ContextMenu } from "../components/ContextMenu";
import { localeDict, t } from "../i18n";
import { playingRow, type NowPlaying } from "../nowPlaying";
import { dotClassOf } from "../sourcehealth";
import { breadcrumbCrumbs, crumbDepth, pushCrumbSeg } from "../breadcrumb";
import { allSourcesEntries, archiveItemId, autoListView, groupRootEntries, hasRemoteCovers, isArchiveItemUri, isRecordingUri, isScannableKind, kindIconName, kindLabel, sourceCardSub, sourceIdFromUri } from "../sources";
import { useCached, useSayError } from "../pageCache";
import { withFormatQuery } from "../searchSort";
import { forgetPlace, LongList, useKept, usePlace } from "../usePlace";
import type { Say } from "../components/Toast";
import { useEffect, useMemo, useRef, useState, type MouseEvent } from "react";

type MenuState = { x: number; y: number; entry: BrowseEntry } | null;

/// Un segment de chemin de parcours : on navigue par URI (les object_id UPnP
/// contiennent des '/', on ne peut pas reconstruire l'URI depuis les noms).
type BrowseSeg = { name: string; uri: string };

const NO_ENTRIES: BrowseEntry[] = [];

export function Browse({ sources, src, upnpDevs, health, onPickSource, playUri, act, say, browseTarget, onBrowseTargetDone, onBack, current }: { sources: Source[]; src: string | null; upnpDevs: UpnpDevice[]; health: Record<string, SourceHealth>; onPickSource: (id: string | null) => void; playUri: (u: string, title?: string) => void; act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>; say: Say; browseTarget?: string | null; onBrowseTargetDone?: () => void; onBack?: () => void; current?: NowPlaying | null }) {
  const handlers = useRef<{ open: (e: BrowseEntry) => void; menu: (ev: MouseEvent, e: BrowseEntry) => void }>(null!);
  // The folder open in a source; another source opens at its root, and so does this one after it.
  const [place, setPlace] = useKept<{ src: string | null; path: BrowseSeg[] }>("browse", { src, path: [] });
  if (place.src !== src) setPlace({ src, path: [] });
  const path = place.path;
  const setPath = (next: BrowseSeg[]) => setPlace({ src, path: next });
  // #510 : pour les sources streaming à pochettes distantes (qobuz, jamendo),
  // un dossier 100 % audio (playlist, album) s'affiche par défaut en liste
  // comme play.qobuz.com ; dès que l'utilisateur touche au sélecteur, son
  // choix est conservé.
  const [gridChoice, setGridChoice] = useKept<boolean | null>("browse.grid", null);
  const [menu, setMenu] = useState<MenuState>(null);
  const [menuSub, setMenuSub] = useState<null | "playlists">(null);
  const [playlists, setPlaylists] = useState<Playlist[]>([]);
  const [copyTarget, setCopyTarget] = useState<BrowseEntry | null>(null);
  // #152 : extraction d'une archive .zip en cours.
  const [extracting, setExtracting] = useState(false);
  // #160 : aucune source sélectionnée -> racine « Toutes les sources »
  const allRoot = src === null;
  const id = src;
  // Racine « upnp://<location> » (serveur découvert, #11) ou source configurée.
  const isUpnp = !!id && id.startsWith("upnp://");
  const rootUri = !allRoot && id ? (isUpnp ? id : `src://${id}/`) : null;
  const rawUri = path.length > 0 ? path[path.length - 1].uri : rootUri ?? "";
  // #552 : filtre de format sur un item archive.org -> query `?format=…` sur
  // l'URI de liste (le backend filtre, « Tout lire » / « File » suivent).
  const [fmt, setFmt] = useState("");
  const srcKind = id && !isUpnp ? sources.find((s2) => s2.id === id)?.kind : null;
  const isItemDir = !allRoot && srcKind === "archive" && isArchiveItemUri(rawUri);
  const curUri = isItemDir && fmt ? withFormatQuery(rawUri, fmt) : rawUri;

  // racine « Toutes les sources » : liste client, pas d'appel API
  const rootEntries = useMemo(() => allSourcesEntries(sources, upnpDevs), [sources, upnpDevs]);
  const folder = useCached(rootUri ? api.browse : null, curUri);
  useSayError(say, folder);
  const entries = allRoot ? rootEntries : folder.data ?? NO_ENTRIES;
  const loading = !!rootUri && !folder.data && !folder.error;
  const pageOf = (uri: string) => `browse/${uri}`;
  usePlace(pageOf(curUri), !loading);
  // #671: Back returns to where Browse was opened from (search), else goes up one level.
  const entryDepth = useRef(0);
  const goBack = onBack && path.length <= entryDepth.current ? onBack
    : path.length > 0 ? () => setPath(path.slice(0, -1))
    : !allRoot ? () => onPickSource(null) : null;
  // navigation dans un autre dossier : le filtre format est réinitialisé
  useEffect(() => { setFmt(""); }, [path]);
  // #186 : navigation demandée vers un URI précis (ex. dossier d'un résultat de
  // recherche « Sources externes ») : on reconstruit le fil d'Ariane jusqu'au
  // dossier, le dernier segment garde l'URI exact de la cible.
  useEffect(() => {
    if (!browseTarget || !browseTarget.startsWith("src://") || !onBrowseTargetDone) return;
    const rest = browseTarget.slice("src://".length);
    const slash = rest.indexOf("/");
    const tid = slash < 0 ? rest : rest.slice(0, slash);
    if (tid !== id) { onBrowseTargetDone(); return; }
    const rel = slash < 0 ? "" : rest.slice(slash + 1);
    const names = rel.split("/").filter(Boolean);
    let cur = `src://${tid}`;
    entryDepth.current = names.length;
    setPath(names.map((n, i) => {
      cur += `/${n}`;
      let name = n;
      try { name = decodeURIComponent(n); } catch { /* gardé tel quel */ }
      return { name, uri: i === names.length - 1 ? browseTarget : `${cur}/` };
    }));
    onBrowseTargetDone();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [browseTarget]);
  useEffect(() => {
    setMenu(null);
    setMenuSub(null);
  }, [id, curUri]);

  // #510 : vue liste automatique pour les dossiers 100 % pistes/articles des
  // sources autoListView (qobuz, jamendo) — comme la page playlist de play.qobuz.com.
  const autoList = sources.some((s2) => s2.id === id && autoListView(s2.kind));
  const grid = gridChoice ?? !(autoList && entries.length > 0 && entries.every((e) => !e.is_dir));

  if (!allRoot && !rootUri) return <div className="empty">Aucune source configurée — ajoutez-en une dans « Sources &amp; réglages ».</div>;
  const source = sources.find((s) => s.id === id);
  // #510 : source avec pochettes distantes (cover_url) -> les pistes et
  // articles affichent leur image via /api/browse/cover, repli icône si 404.
  const remoteCovers = !!source && hasRemoteCovers(source.kind);
  const upnpDev = upnpDevs.find((d) => id?.startsWith(`upnp://${d.location}`));
  const rootName = allRoot ? t("Toutes les sources") : source?.name ?? upnpDev?.friendly_name ?? t("UPnP/DLNA");
  const srcById = new Map(sources.map((s) => [s.id, s]));
  // #430 : racine « Toutes les sources » découpée en sections façon Nova.
  const groups = allRoot ? groupRootEntries(entries, sources, upnpDevs) : null;
  // Icône / pastille / libellé d'une carte « source » en racine toutes-sources.
  const iconFor = (e: BrowseEntry) => { const sid = sourceIdFromUri(e.uri); const s = sid ? srcById.get(sid) : undefined; return s ? kindIconName(s.kind) : "server"; };
  const dotFor = (e: BrowseEntry) => { const sid = sourceIdFromUri(e.uri); if (!sid || sid.startsWith("upnp://")) return ""; const s = srcById.get(sid); return s ? dotClassOf(s.enabled, health[s.id]) : ""; };
  const labelFor = (e: BrowseEntry) => { const sid = sourceIdFromUri(e.uri); const s = sid ? srcById.get(sid) : undefined; return s ? sourceCardSub(s) : t("UPnP/DLNA"); };

  // Un clic simple ouvre un dossier ou lance un fichier audio (plus de double clic).
  const openEntry = (e: BrowseEntry) => {
    if (e.is_dir) forgetPlace(pageOf(e.uri)); // opened, not come back to: at its top
    if (allRoot) { const sid = sourceIdFromUri(e.uri); if (sid) onPickSource(sid); return; }
    // #507 : setPath fonctionnel + dédup par uri — recliquer une card pendant le chargement n'empile plus le fil d'Ariane
    if (e.is_dir) setPlace((p) => ({ src, path: pushCrumbSeg(p.src === src ? p.path : [], { name: e.name, uri: e.uri }) }));
    else if (e.is_audio) playUri(e.uri, e.name);
  };

  const openMenu = (e: MouseEvent, entry: BrowseEntry) => {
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
    catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    void entry;
  };

  const addEntryToPlaylist = async (pid: string, pname: string, entry: BrowseEntry) => {
    try {
      const r = await api.playlistAdd(pid, entry.uri);
      say(`Ajouté à « ${pname} » (${r.added} piste${r.added > 1 ? "s" : ""})`);
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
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
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
  };

  // #184/#208 : supprime un fichier d'une source locale/USB (les enregistrements
  // radio vivent sous « Enregistrements radio/ », mais tout fichier local est supprimable).
  // #152 : « Extraire ici… » décompresse l'archive à côté du .zip.
  const extractArchive = async (entry: BrowseEntry) => {
    if (!id || extracting) return;
    setExtracting(true);
    try {
      const rep = await api.extractSource(id, entry.uri);
      say(t("Archive extraite : {n} fichiers vers {dest}", { n: rep.files, dest: rep.dest }));
    } catch (e) {
      say(e instanceof Error ? e.message : String(e), "error");
    } finally {
      setExtracting(false);
    }
  };

  const deleteFileEntry = (entry: BrowseEntry) => {
    closeMenu();
    const recording = isRecordingUri(entry.uri);
    const msg = recording
      ? t("Supprimer « {name} » de vos enregistrements radio ?", { name: entry.name })
      : t("Supprimer définitivement « {name} » ?", { name: entry.name });
    if (!window.confirm(msg)) return;
    act(() => api.deleteFile(entry.uri), recording ? t("Enregistrement supprimé") : t("Fichier supprimé"));
  };

  handlers.current = { open: openEntry, menu: openMenu };
  const playing = entries[playingRow(entries.map((e) => e.uri), current)];
  const itemProps = (e: BrowseEntry) => ({
    entry: e, playing: e === playing, allRoot, remoteCovers, handlers, locale: localeDict(),
    icon: allRoot ? iconFor(e) : "", dot: dotFor(e), label: allRoot ? labelFor(e) : "",
  });
  const cardEl = (e: BrowseEntry) => <BrowseCard key={e.uri} {...itemProps(e)} />;

  return (
    <div>
      <div className="toolbar">
        {goBack && <button className="icon-btn" aria-label={t("Retour")} title={t("Retour")} onClick={goBack}><Icon name="back" size={18} /></button>}
        <div className="crumb">
          {/* #317 : le fil d'Ariane reflète l'arborescence réelle de la source :
              🏠 Toutes les sources › <source> › dossier › … (plus de ←/🏠 au milieu). */}
          {breadcrumbCrumbs({
            allRoot,
            rootLabel: t("Toutes les sources"),
            sourceLabel: allRoot ? null : rootName,
            sourceIcon: allRoot ? null : source ? kindIconName(source.kind) : "server",
            path,
          }).map((c, i) => (
            <span key={c.id}>
              {i > 0 && <span className="crumb-sep">›</span>}
              <button
                className="crumb-btn"
                disabled={c.active}
                onClick={() => {
                  const depth = crumbDepth(c.id, path.length);
                  if (depth < 0) onPickSource(null);
                  else setPath(path.slice(0, depth));
                }}
                title={c.id === "all" ? t("Toutes les sources") : c.id === "src" ? "Racine de la source" : c.label}
                aria-label={c.iconOnly ? c.label : undefined}
              >
                {c.iconName && <Icon name={c.iconName} size={14} />}
                {!c.iconOnly && ` ${c.label}`}
              </button>
            </span>
          ))}
        </div>
        <div className="spacer" />
        {!allRoot && (
          <>
            <button className="btn ghost sm" onClick={() => act(() => api.play(curUri), "Lecture du dossier…")} title="Lire tout le dossier"><Icon name="play" size={14} filled /> Tout lire</button>
            <button className="btn ghost sm" onClick={() => act(() => api.queueAdd(curUri), "Ajouté à la file d'attente")} title="Ajouter tout le dossier à la file"><Icon name="plus" size={14} /> File</button>
            {/* #665 */}
            {isItemDir && <ArchiveItemActions identifier={archiveItemId(rawUri)!} tracks={loading ? [] : entries.filter((e) => e.is_audio && !e.is_dir)} say={say} />}
          </>
        )}
        <div className="seg">
          <button className={`seg-btn icon ${grid ? "active" : ""}`} onClick={() => setGridChoice(true)} title="Grille"><Icon name="grid" size={16} /></button>
          <button className={`seg-btn icon ${!grid ? "active" : ""}`} onClick={() => setGridChoice(false)} title="Liste"><Icon name="list" size={16} /></button>
        </div>
      </div>
      <h1><Icon name={allRoot ? "server" : source ? kindIconName(source.kind) : "server"} size={28} /> {rootName}</h1>
      {isItemDir && entries.some((e) => !e.is_dir && e.is_audio) && (
        <div className="chips" style={{ marginTop: 0, marginBottom: 8 }}>
          {([["", t("Tous formats")], ["flac", "FLAC"], ["mp3", "MP3"], ["dsf-dff", "DSF/DFF"]] as const).map(([v, label]) => (
            <button key={v || "all"} className={`chip chip-btn ${fmt === v ? "active" : ""}`} onClick={() => setFmt(v)}>{label}</button>
          ))}
        </div>
      )}
      {loading && <div className="empty">Chargement…</div>}
      {!loading && grid && allRoot && groups && (
        <>
          {groups.music.length > 0 && (
            <section className="browse-sec">
              <h2>{t("Ma musique")}</h2>
              <div className="grid">{groups.music.map(cardEl)}</div>
            </section>
          )}
          {groups.streaming.length > 0 && (
            <section className="browse-sec">
              <h2>{t("Streaming & radios")}</h2>
              <div className="grid">{groups.streaming.map(cardEl)}</div>
            </section>
          )}
        </>
      )}
      {!loading && grid && !allRoot && (
        <LongList key={curUri} page={pageOf(curUri)} items={entries} className="grid">{cardEl}</LongList>
      )}
      {!loading && !grid && <LongList key={curUri} page={pageOf(curUri)} items={entries}>{(e) => <BrowseRow key={e.uri} {...itemProps(e)} />}</LongList>}
      {!loading && entries.length === 0 && <div className="empty">{allRoot ? "Aucune source configurée — ajoutez-en une dans « Sources & réglages »." : t("Dossier vide.")}</div>}

      {menu && (
        <ContextMenu x={menu.x} y={menu.y} title={menu.entry.name} onClose={closeMenu}>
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
                {archiveItemId(menu.entry.uri) && (
                  <div className="ctx-item" onClick={() => { window.open(`https://archive.org/details/${archiveItemId(menu.entry.uri)}`, "_blank", "noopener"); closeMenu(); }}><Icon name="globe" size={16} /> {t("Ouvrir dans archive.org")}</div>
                )}
                {!allRoot && !isUpnp && (
                  <>
                    {source && isScannableKind(source.kind) && (
                      <div className="ctx-item" onClick={() => { if (id) act(async () => { await api.scan(id); }, "Mise à jour du dossier lancée"); closeMenu(); }}><Icon name="refresh" size={16} /> Mettre à jour le dossier</div>
                    )}
                    <div className="ctx-item" onClick={() => { window.location.href = api.exportUrl(menu.entry.uri, menu.entry.name.replace(/\.[^.]+$/, "")); closeMenu(); }}><Icon name="download" size={16} /> Télécharger (ZIP)</div>
                    <div className="ctx-item" onClick={() => { setCopyTarget(menu.entry); closeMenu(); }}><Icon name="copy" size={16} /> Copier vers une autre source…</div>
                    {menu.entry.is_dir && isZipEntry(menu.entry) && source && (source.kind === "local" || source.kind === "usb") && (
                      <div className="ctx-item" onClick={() => { void extractArchive(menu.entry); closeMenu(); }}>
                        <Icon name="download" size={16} /> {extracting ? t("Extraction en cours…") : t("Extraire ici…")}
                      </div>
                    )}
                  </>
                )}
                {!allRoot && !isUpnp && !menu.entry.is_dir && source && (source.kind === "local" || source.kind === "usb") && (
                  <div className="ctx-item" style={{ color: "var(--error)" }} onClick={() => deleteFileEntry(menu.entry)}><Icon name="trash" size={16} /> {isRecordingUri(menu.entry.uri) ? t("Supprimer l'enregistrement") : t("Supprimer le fichier")}</div>
                )}
              </>
            )}
        </ContextMenu>
      )}

      {copyTarget && (
        <CopyModal entry={copyTarget} sources={sources} currentSrcId={id ?? ""} onClose={() => setCopyTarget(null)} say={say} />
      )}
    </div>
  );
}

export function CopyModal({ entry, sources, currentSrcId, onClose, say }: { entry: BrowseEntry; sources: Source[]; currentSrcId: string; onClose: () => void; say: Say }) {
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
      if (r.errors.length > 0) say(`Copie terminée avec ${r.errors.length} erreur(s): ${r.errors[0]}`, "error");
      else say(`Copié : ${r.files} fichier(s), ${fmtBytes(r.bytes)}`);
      onClose();
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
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

