import { Icon } from "../Icon";
import { api, fmtTime, type PlaylistDetail, type SearchResults, type Track } from "../api";
import { rememberName } from "../browseNames";
import { BrowseBtn, FavHeart } from "../components/FavHeart";
import { SmartImg } from "../components/SmartImg";
import { TrackTable } from "../components/TrackTable";
import { t } from "../i18n";
import { playingProps, playingRow, type NowPlaying } from "../nowPlaying";
import { useCached } from "../pageCache";
import { hasBitDepth } from "../player";
import { albumFolderUri, archiveItemId } from "../sources";
import { cl } from "../text";
import { underHeader } from "../underHeader";
import { forgetPlace, LongList, useKept, usePlace } from "../usePlace";
import { AlbumView } from "./library/AlbumView";
import { ArtistView } from "./library/ArtistView";
import { type LibProps } from "./types";
import type { Say } from "../components/Toast";
import { useCallback, useEffect, useState } from "react";

/// #559 : ouvre le dossier de l'album dans la vue Parcourir (parent commun des
/// pistes, ce qui couvre les albums multi-disques rangés dans un dossier par disque).
export async function openAlbumInBrowse(id: string, openSource: (target: string) => void, say: Say): Promise<void> {
  try {
    const d = await api.album(id);
    const target = albumFolderUri((d.tracks ?? []).map((tr) => tr.uri));
    if (target) openSource(target);
    else say(t("Cet album n'est pas sur une source parcourable"), "error");
  } catch (e) {
    say(e instanceof Error ? e.message : String(e), "error");
  }
}

export function Library({ playTrack, playAll, playUri, openSource, say, searchNonce, searchQ, onClearSearch, searchSource, pendingArtist, onPendingArtistDone, pendingAlbum, onPendingAlbumDone, favs, onToggleFav, current }: { current?: NowPlaying | null; playTrack: (t: Track) => void; playAll: (t: Track[]) => void; playUri: (u: string, title?: string) => void; openSource: (id: string) => void; say: Say; refresh: () => Promise<void>; searchNonce: number; searchQ: string; onClearSearch: () => void; searchSource?: string; pendingArtist: { id: string; name: string } | null; onPendingArtistDone: () => void; pendingAlbum: { id: string; title: string; artist: string } | null; onPendingAlbumDone: () => void } & LibProps) {
  const [tab, setTab] = useKept<"tracks" | "albums" | "artists">("library.tab", "tracks");
  // Onglet Titres paginé (#89) : on ne charge jamais les 16 k pistes d'un coup.
  const titles = useCached(api.titles);
  const tracks = titles.data?.items ?? null;
  const tracksTotal = titles.data?.total ?? 0;
  const [tracksLoading, setTracksLoading] = useState(false);
  const { data: albums } = useCached(api.albums);
  const { data: artists } = useCached(api.artists);
  const [q, setQ] = useState("");
  const [searching, setSearching] = useState(false);
  const [results, setResults] = useState<SearchResults | null>(null);
  const [kind, setKind] = useState<"all" | "tracks" | "albums" | "artists" | "playlists" | "radios" | "sources">("all");
  const [srcFilter, setSrcFilter] = useState("");
  // Chip de format archive.org (#150) : ajouté à la requête comme `format:xxx`.
  const [fmt, setFmt] = useState("");
  const sources = useCached(api.sources).data ?? [];
  const [plDetail, setPlDetail] = useState<PlaylistDetail | null>(null);
  // Asked by the home page: opened at the first drawing, without the lists behind.
  const [albumDetail, setAlbumDetail] = useState(pendingAlbum);
  const [artistDetail, setArtistDetail] = useState(pendingArtist);
  // Left by Back or by the menu, an artist opens at its top next time; not while one of its albums is open.
  const artistId = artistDetail?.id;
  useEffect(() => (artistId === undefined ? undefined : () => forgetPlace(`artist/${artistId}`)), [artistId]);
  const TRACKS_PAGE = 200;
  const loadMoreTitles = () => {
    setTracksLoading(true);
    api.moreTitles().catch(() => {}).finally(() => setTracksLoading(false));
  };
  usePlace(albumDetail || artistDetail ? null : plDetail ? "" : searching ? `library/search/${q}` : `library/${tab}`,
    plDetail ? true : searching ? results !== null : { tracks, albums, artists }[tab] !== null);
  // Ouverture demandée depuis l'accueil (carte artiste/album) : on ouvre la vue correspondante.
  useEffect(() => {
    if (pendingArtist) { setArtistDetail(pendingArtist); setAlbumDetail(null); onPendingArtistDone(); }
  }, [pendingArtist, onPendingArtistDone]);
  useEffect(() => {
    if (pendingAlbum) { setAlbumDetail(pendingAlbum); setArtistDetail(null); onPendingAlbumDone(); }
  }, [pendingAlbum, onPendingAlbumDone]);
  // #186 : recherche lancée depuis Parcourir avec une source sélectionnée -> filtre posé
  useEffect(() => {
    if (searchSource) setSrcFilter(searchSource);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [searchSource]);
  const runSearch = (query: string, src: string) => {
    if (!query.trim()) {
      setSearching(false);
      setResults(null);
      return;
    }
    setSearching(true);
    // #150 : chip format archive.org -> `format:flac` / `format:(dsf OR dff)` passé tel quel.
    const f = fmt ? (fmt === "dsf-dff" ? " format:(dsf OR dff)" : ` format:${fmt}`) : "";
    api.search(`${query.trim()}${f}`, src || undefined).then(setResults).catch(() => {});
  };
  // La recherche vient de la topbar unique (#99) : on débounce à 250 ms car chaque
  // frappe en Bibliothèque bump le nonce.
  useEffect(() => {
    if (searchNonce > 0) {
      const h = setTimeout(() => {
        setQ(searchQ);
        setKind("all");
        runSearch(searchQ, srcFilter);
      }, 250);
      return () => clearTimeout(h);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [searchNonce, srcFilter, fmt]);
  // Recherche instantanée (debounce 250 ms) pendant que le mode recherche est actif.
  useEffect(() => {
    if (!searching || !q.trim()) return;
    const h = setTimeout(() => runSearch(q, srcFilter), 250);
    return () => clearTimeout(h);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [q, srcFilter, searching, fmt]);
  const clearSearch = () => {
    setSearching(false);
    setResults(null);
    setQ("");
    onClearSearch();
  };
  // #559 : bouton « Parcourir » des cartes album -> vue Parcourir sur le dossier de l'album.
  const browseAlbum = useCallback((id: string) => { void openAlbumInBrowse(id, openSource, say); }, [openSource, say]);
  if (albumDetail) {
    return <AlbumView id={albumDetail.id} title={albumDetail.title} artist={albumDetail.artist} current={current} playAll={playAll} playTrack={playTrack} say={say} favs={favs} onToggleFav={onToggleFav} onBrowseAlbum={browseAlbum} onBack={() => setAlbumDetail(null)} />;
  }
  if (artistDetail) {
    return <ArtistView id={artistDetail.id} name={artistDetail.name} current={current} playAll={playAll} favs={favs} onToggleFav={onToggleFav} onBrowseAlbum={browseAlbum} onBack={() => setArtistDetail(null)} onOpenAlbum={(a) => setAlbumDetail(a)} />;
  }
  if (plDetail) {
    return (
      <div>
        <div className="toolbar">
          <button className="btn ghost sm" onClick={() => setPlDetail(null)}><Icon name="back" size={16} /> {t("Retour")}</button>
          <div className="spacer" />
          <button className="btn sm" disabled={!plDetail.tracks.length} onClick={() => playAll(plDetail.tracks)}><Icon name="play" size={14} filled /> {t("Tout lire")}</button>
        </div>
        <h1>{plDetail.playlist.name}</h1>
        <TrackTable tracks={plDetail.tracks} current={current} playAll={playAll} favs={favs} onToggleFav={onToggleFav} />
      </div>
    );
  }
  return (
    <div>
      {searching ? (
        results ? (
        <div>
          <div className="toolbar" style={{ marginBottom: 8 }}>
            <div className="spacer" />
            <button className="btn ghost sm" onClick={clearSearch}>{t("Effacer la recherche")}</button>
          </div>
          <div className="chips" style={{ marginTop: 0, marginBottom: 4 }}>
            {([["all", t("Tous")], ["tracks", `${t("Titres")} (${results.tracks.total})`], ["albums", `${t("Albums")} (${results.albums.total})`], ["artists", `${t("Artistes")} (${results.artists.total})`], ["playlists", `${t("Listes")} (${results.playlists.total})`], ["radios", `${t("Radios")} (${results.radios?.total ?? 0})`], ["sources", `${t("Sources")} (${results.sources?.total ?? 0})`]] as const).map(([k, label]) => (
              <button key={k} className={`chip chip-btn ${kind === k ? "active" : ""}`} onClick={() => setKind(k)}>{label}</button>
            ))}
          </div>
          {sources.some((s) => s.enabled) && (
            <div className="chips" style={{ marginTop: 0, marginBottom: 8 }}>
              <button className={`chip chip-btn ${srcFilter === "" ? "active" : ""}`} onClick={() => setSrcFilter("")}>{t("Toutes les sources")}</button>
              {sources.filter((s) => s.enabled).map((s) => (
                <button key={s.id} className={`chip chip-btn ${srcFilter === s.id ? "active" : ""}`} onClick={() => setSrcFilter(s.id)}>{s.name}</button>
              ))}
            </div>
          )}
          {results.sources?.items.some((e) => archiveItemId(e.uri)) && (
            <div className="chips" style={{ marginTop: 0, marginBottom: 8 }}>
              {([["", t("Tous formats")], ["flac", "FLAC"], ["mp3", "MP3"], ["dsf-dff", "DSF/DFF"]] as const).map(([v, label]) => (
                <button key={v || "all"} className={`chip chip-btn ${fmt === v ? "active" : ""}`} onClick={() => setFmt(v)}>{label}</button>
              ))}
            </div>
          )}
          {results.tracks.total + results.albums.total + results.artists.total + results.playlists.total + (results.radios?.total ?? 0) + (results.sources?.total ?? 0) === 0 && (
            <div className="empty">{t("Aucun résultat pour « {q} »", { q })}</div>
          )}
          {(kind === "all" || kind === "artists") && results.artists.items.length > 0 && (
            <>
              <h2>{t("Artistes")} ({results.artists.total})</h2>
              <table className="tracks"><tbody>
                {results.artists.items.map((a) => <tr key={a.id} className="link" onClick={() => setArtistDetail({ id: a.id, name: a.name })}><td>{a.name}</td><td className="meta"><FavHeart on={favs.artists.includes(a.id)} onToggle={() => onToggleFav("artist", a.id)} /> {cl(a.album_count, "album", "albums")}</td></tr>)}
              </tbody></table>
            </>
          )}
          {(kind === "all" || kind === "albums") && results.albums.items.length > 0 && (
            <>
              <h2>{t("Albums")} ({results.albums.total})</h2>
              <div className="grid">
                {results.albums.items.map((a) => (
                  <div key={a.id} className="card" onClick={() => setAlbumDetail({ id: a.id, title: a.title, artist: a.artist })}>
                    <div className="cover"><SmartImg local={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.albumImageUrl(a.id)} icon="note" />
                      <FavHeart on={favs.albums.includes(a.id)} onToggle={() => onToggleFav("album", a.id)} />
                    </div>
                    <div className="t">{a.title}</div>
                    <div className="s">{a.artist} · {cl(a.track_count, "titre", "titres")} · {fmtTime(a.duration_secs)}</div>
                  </div>
                ))}
              </div>
            </>
          )}
          {(kind === "all" || kind === "playlists") && results.playlists.items.length > 0 && (
            <>
              <h2>{t("Listes de lecture")} ({results.playlists.total})</h2>
              <table className="tracks"><tbody>
                {results.playlists.items.map((p) => (
                  <tr key={p.id} className="link" onClick={() => api.playlist(p.id).then(setPlDetail).catch(() => {})}>
                    <td><Icon name="playlist" size={16} /> {p.name}</td>
                    <td className="meta">{cl(p.track_ids.length, "titre", "titres")}</td>
                  </tr>
                ))}
              </tbody></table>
            </>
          )}
          {(kind === "all" || kind === "radios") && (results.radios?.items.length ?? 0) > 0 && results.radios && (
            <>
              <h2>{t("Radios")} ({results.radios.total})</h2>
              <table className="tracks"><tbody>
                {results.radios.items.map((r, i, list) => (
                  <tr key={r.id} {...playingProps(i === playingRow(list.map((x) => x.url), current), "link")} onClick={() => api.playRadio(r.id).catch(() => {})}>
                    <td><Icon name="radio" size={16} /> {r.name}</td>
                    <td className="meta">{r.origin === "favorite" ? t("Favori") : r.origin === "builtin" ? t("Intégrée") : t("Source")}</td>
                  </tr>
                ))}
              </tbody></table>
            </>
          )}
          {(kind === "all" || kind === "sources") && (results.sources?.items.length ?? 0) > 0 && results.sources && (
            <>
              <h2>{t("Sources externes")} ({results.sources.total})</h2>
              <table className="tracks"><tbody>
                {results.sources.items.map((e, i, list) => (
                  <tr key={e.uri} {...playingProps(i === playingRow(list.map((x) => x.uri), current), "link")} onClick={() => { if (e.is_audio) playUri(e.uri, e.name); else { rememberName(e.uri, e.name); openSource(e.uri); } }}>
                    <td><Icon name={e.is_dir ? "folder" : "note"} size={16} /> {e.name}</td>
                    <td className="meta">{e.is_dir ? "" : e.format?.kind === "pcm" && (!e.format.codec || e.format.codec === "other" || hasBitDepth(e.format.codec)) ? `${e.format.bits} bits / ${Math.round((e.format.sample_rate ?? 0) / 1000)} kHz` : t("Piste")}</td>
                    <td>{archiveItemId(e.uri) && (
                      <button className="icon-btn" title={t("Ouvrir dans archive.org")} onClick={(ev) => { ev.stopPropagation(); window.open(`https://archive.org/details/${archiveItemId(e.uri)}`, "_blank", "noopener"); }}><Icon name="globe" size={16} /></button>
                    )}</td>
                  </tr>
                ))}
              </tbody></table>
            </>
          )}
          {(kind === "all" || kind === "tracks") && results.tracks.items.length > 0 && (
            <>
              <h2>{t("Titres")} ({results.tracks.total})</h2>
              <TrackTable tracks={results.tracks.items} current={current} playAll={playAll} favs={favs} onToggleFav={onToggleFav} />
            </>
          )}
        </div>
        ) : (
          <div className="empty">{t("Recherche…")}</div>
        )
      ) : (
        <>
      <div className="toolbar lib-bar" ref={underHeader}>
        <div className="seg">
          {([["tracks", t("Titres")], ["albums", t("Albums")], ["artists", t("Artistes")]] as const).map(([k, label]) => (
            <button key={k} className={`seg-btn ${tab === k ? "active" : ""}`} onClick={() => setTab(k)}>{label}</button>
          ))}
        </div>
      </div>
      {tab === "tracks" && (
        <>
          <TrackTable tracks={tracks ?? []} paged loading={tracks === null} current={current} playAll={playAll} favs={favs} onToggleFav={onToggleFav} />
          {tracks !== null && tracks.length < tracksTotal && (
            <div className="see-more">
              <button className="btn ghost" disabled={tracksLoading} onClick={loadMoreTitles}>
                {tracksLoading ? t("Chargement…") : t("Voir plus ({n} restantes)", { n: tracksTotal - tracks.length })}
              </button>
            </div>
          )}
          {tracks !== null && tracks.length >= tracksTotal && tracksTotal > TRACKS_PAGE && (
            <div className="empty" style={{ padding: "12px 0" }}>{t("{n} titres au total", { n: tracksTotal })}</div>
          )}
        </>
      )}
      {tab === "albums" && (albums === null ? <div className="empty">{t("Chargement…")}</div> : (
        <LongList page="library/albums" items={albums} className="grid">
          {(a) => (
            <div key={a.id} className="card" onClick={() => setAlbumDetail({ id: a.id, title: a.title, artist: a.artist })}>
              <div className="cover"><SmartImg local={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.albumImageUrl(a.id)} icon="note" />
                <FavHeart on={favs.albums.includes(a.id)} onToggle={() => onToggleFav("album", a.id)} />
                <BrowseBtn onClick={() => browseAlbum(a.id)} />
              </div>
              <div className="t">{a.title}</div>
              <div className="s">{a.artist} · {cl(a.track_count, "titre", "titres")} · {fmtTime(a.duration_secs)}</div>
            </div>
          )}
        </LongList>
      ))}
      {tab === "artists" && (artists === null ? <div className="empty">{t("Chargement…")}</div> : (
        <LongList page="library/artists" items={artists} className="artist-grid">
          {(a) => (
            <div key={a.id} className="artist-card" onClick={() => setArtistDetail({ id: a.id, name: a.name })}>
              <div className="artist-cover"><SmartImg local={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.artistImageUrl(a.id)} icon="user" size={52} /></div>
              <div className="artist-name" title={a.name}>{a.name}</div>
              <div className="artist-sub"><FavHeart on={favs.artists.includes(a.id)} onToggle={() => onToggleFav("artist", a.id)} /> {cl(a.album_count, "album", "albums")}</div>
            </div>
          )}
        </LongList>
      ))}
        </>
      )}
    </div>
  );
}


/// Vue Favoris (#68) : albums, artistes et titres aimés, résolus côté serveur.
export function FavoritesView({ playAll, favs, onToggleFav, openAlbum, openArtist, openSource, say, current }: { current?: NowPlaying | null; playAll: (t: Track[]) => void; openAlbum: (a: { id: string; title: string; artist: string }) => void; openArtist: (a: { id: string; name: string }) => void; openSource: (target: string) => void; say: Say } & LibProps) {
  const { data: resolved, error } = useCached(api.favoritesResolved);
  const data = resolved ?? (error ? { tracks: [], albums: [], artists: [] } : null);
  usePlace("favorites", data !== null);
  // #559 : bouton « Parcourir » des cartes album favoris.
  const browseAlbum = (id: string) => { void openAlbumInBrowse(id, openSource, say); };
  const empty = !data || (data.tracks.length === 0 && data.albums.length === 0 && data.artists.length === 0);
  return (
    <div>
      <h1 style={{ display: "flex", alignItems: "center", gap: 8 }}><Icon name="heart" size={22} filled /> {t("Favoris")}</h1>
      {!data ? <div className="empty">{t("Chargement…")}</div> : empty ? (
        <div className="empty">{t("Aucun favori pour l’instant — touchez le cœur sur un titre, un album ou un artiste.")}</div>
      ) : (
        <>
          {data.albums.length > 0 && (
            <>
              <h2>{t("Albums")} ({data.albums.length})</h2>
              <div className="grid">
                {data.albums.map((a) => (
                  <div key={a.id} className="card" onClick={() => openAlbum({ id: a.id, title: a.title, artist: a.artist })}>
                    <div className="cover"><SmartImg local={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.albumImageUrl(a.id)} icon="note" />
                      <FavHeart on onToggle={() => onToggleFav("album", a.id)} />
                      <BrowseBtn onClick={() => browseAlbum(a.id)} />
                    </div>
                    <div className="t">{a.title}</div>
                    <div className="s">{a.artist}{a.year ? <> · <a className="year-link" title={t("Ouvrir dans Parcourir")} onClick={(e) => { e.stopPropagation(); browseAlbum(a.id); }}>{a.year}</a></> : ""} · {cl(a.track_count, "titre", "titres")}</div>
                  </div>
                ))}
              </div>
            </>
          )}
          {data.artists.length > 0 && (
            <>
              <h2>{t("Artistes")} ({data.artists.length})</h2>
              <table className="tracks"><tbody>
                {data.artists.map((a) => (
                  <tr key={a.id} className="link" onClick={() => openArtist({ id: a.id, name: a.name })}>
                    <td>{a.name}</td>
                    <td className="meta"><FavHeart on onToggle={() => onToggleFav("artist", a.id)} /> {cl(a.album_count, "album", "albums")}</td>
                  </tr>
                ))}
              </tbody></table>
            </>
          )}
          {data.tracks.length > 0 && (
            <>
              <h2>{t("Titres")} ({data.tracks.length})</h2>
              <TrackTable tracks={data.tracks} current={current} favs={favs} onToggleFav={onToggleFav} playAll={playAll} />
            </>
          )}
        </>
      )}
    </div>
  );
}

