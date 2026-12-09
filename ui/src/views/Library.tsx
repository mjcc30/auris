import { Icon } from "../Icon";
import { api, fmtTime, type Album, type Artist, type ArtistDetail, type ArtistInfo, type FavoritesResolved, type PlaylistDetail, type ScanStatus, type SearchResults, type Source, type Track } from "../api";
import { FavHeart, PinButton } from "../components/FavHeart";
import { SmartImg } from "../components/SmartImg";
import { TrackTable } from "../components/TrackTable";
import { t } from "../i18n";
import { archiveItemId } from "../sources";
import { scanPct, scanPhaseKind } from "../scanProgress";
import { cl } from "../text";
import { type LibProps } from "./types";
import { useCallback, useEffect, useRef, useState } from "react";

export function Library({ playTrack, playAll, playUri, openSource, say, refresh, searchNonce, searchQ, onClearSearch, searchSource, pendingArtist, onPendingArtistDone, pendingAlbum, onPendingAlbumDone, favs, onToggleFav, pins, onTogglePin }: { playTrack: (t: Track) => void; playAll: (t: Track[]) => void; playUri: (u: string, title?: string) => void; openSource: (id: string) => void; say: (m: string) => void; refresh: () => Promise<void>; searchNonce: number; searchQ: string; onClearSearch: () => void; searchSource?: string; pendingArtist: { id: string; name: string } | null; onPendingArtistDone: () => void; pendingAlbum: { id: string; title: string; artist: string } | null; onPendingAlbumDone: () => void } & LibProps) {
  const [tab, setTab] = useState<"tracks" | "albums" | "artists">("tracks");
  // Onglet Titres paginé (#89) : on ne charge jamais les 16 k pistes d'un coup.
  const [tracks, setTracks] = useState<Track[] | null>(null);
  const [tracksTotal, setTracksTotal] = useState(0);
  const [tracksLoading, setTracksLoading] = useState(false);
  const [albums, setAlbums] = useState<Album[] | null>(null);
  const [artists, setArtists] = useState<Artist[] | null>(null);
  const [q, setQ] = useState("");
  const [searching, setSearching] = useState(false);
  const [results, setResults] = useState<SearchResults | null>(null);
  const [kind, setKind] = useState<"all" | "tracks" | "albums" | "artists" | "playlists" | "radios" | "sources">("all");
  const [srcFilter, setSrcFilter] = useState("");
  // Chip de format archive.org (#150) : ajouté à la requête comme `format:xxx`.
  const [fmt, setFmt] = useState("");
  const [sources, setSources] = useState<Source[]>([]);
  const [plDetail, setPlDetail] = useState<PlaylistDetail | null>(null);
  const [scanning, setScanning] = useState(false);
  // Progression du scan (#319) : poll de /api/library/scan/status.
  const [scanInfo, setScanInfo] = useState<ScanStatus | null>(null);
  const scanTimer = useRef<number | null>(null);
  const [albumDetail, setAlbumDetail] = useState<{ id: string; title: string; artist: string } | null>(null);
  const [artistDetail, setArtistDetail] = useState<{ id: string; name: string } | null>(null);
  const TRACKS_PAGE = 200;
  const loadTracksPage = (offset: number) => {
    setTracksLoading(true);
    api.tracksPage({ limit: TRACKS_PAGE, offset })
      .then((r) => {
        setTracks((prev) => (offset === 0 ? r.items : [...(prev ?? []), ...r.items]));
        setTracksTotal(r.total);
      })
      .catch(() => {})
      .finally(() => setTracksLoading(false));
  };
  // Ouverture demandée depuis l'accueil (carte artiste/album) : on ouvre la vue correspondante.
  useEffect(() => {
    if (pendingArtist) { setArtistDetail(pendingArtist); setAlbumDetail(null); onPendingArtistDone(); }
  }, [pendingArtist, onPendingArtistDone]);
  useEffect(() => {
    if (pendingAlbum) { setAlbumDetail(pendingAlbum); setArtistDetail(null); onPendingAlbumDone(); }
  }, [pendingAlbum, onPendingAlbumDone]);
  useEffect(() => {
    loadTracksPage(0);
    api.albums().then(setAlbums).catch(() => {});
    api.artists().then(setArtists).catch(() => {});
    api.sources().then(setSources).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // #186 : recherche lancée depuis Parcourir avec une source sélectionnée -> filtre posé
  useEffect(() => {
    if (searchSource) setSrcFilter(searchSource);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [searchSource]);
  const runSearch = (query: string, src: string) => {
    if (!query.trim()) {
      setSearching(false);
      setResults(null);
      loadTracksPage(0);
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
    loadTracksPage(0);
  };
  const stopScanPoll = useCallback(() => {
    if (scanTimer.current) { window.clearInterval(scanTimer.current); scanTimer.current = null; }
  }, []);
  const pollScan = useCallback(async () => {
    try {
      const st = await api.scanStatus();
      setScanInfo(st);
      if (!st.running) {
        stopScanPoll();
        setScanning(false);
        say(t("Scan terminé : {added} ajoutés, {errors} erreurs", { added: st.added, errors: st.errors }));
        refresh();
      }
    } catch { /* réseau coupé : on retente au prochain tick */ }
  }, [refresh, say, stopScanPoll]);
  const startScanPoll = useCallback(() => {
    stopScanPoll();
    scanTimer.current = window.setInterval(pollScan, 800);
  }, [pollScan, stopScanPoll]);
  // Un scan peut déjà tourner (lancé depuis une autre page) : on reprend le poll.
  useEffect(() => {
    api.scanStatus().then((st) => { if (st.running) { setScanning(true); setScanInfo(st); startScanPoll(); } }).catch(() => {});
    return stopScanPoll;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const scan = async () => {
    setScanning(true);
    try {
      const id = (await api.sources()).find((s) => s.enabled)?.id;
      if (!id) { say("Aucune source active"); setScanning(false); return; }
      await api.scan(id);
      say(`Scan de ${id} lancé`);
      startScanPoll();
    } catch (e) { say(e instanceof Error ? e.message : String(e)); setScanning(false); }
  };
  if (albumDetail) {
    return <AlbumView id={albumDetail.id} title={albumDetail.title} artist={albumDetail.artist} playAll={playAll} playTrack={playTrack} say={say} favs={favs} onToggleFav={onToggleFav} pins={pins} onTogglePin={onTogglePin} onBack={() => setAlbumDetail(null)} />;
  }
  if (artistDetail) {
    return <ArtistView id={artistDetail.id} name={artistDetail.name} playAll={playAll} playTrack={playTrack} favs={favs} onToggleFav={onToggleFav} pins={pins} onTogglePin={onTogglePin} onBack={() => setArtistDetail(null)} onOpenAlbum={(a) => setAlbumDetail(a)} />;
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
        <TrackTable tracks={plDetail.tracks} playTrack={playTrack} playAll={playAll} favs={favs} onToggleFav={onToggleFav} />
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
                      <PinButton on={pins.albums.includes(a.id)} onToggle={() => onTogglePin("album", a.id)} />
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
                    <td className="meta"><PinButton on={pins.playlists.includes(p.id)} onToggle={() => onTogglePin("playlist", p.id)} /> {cl(p.track_ids.length, "titre", "titres")}</td>
                  </tr>
                ))}
              </tbody></table>
            </>
          )}
          {(kind === "all" || kind === "radios") && (results.radios?.items.length ?? 0) > 0 && results.radios && (
            <>
              <h2>{t("Radios")} ({results.radios.total})</h2>
              <table className="tracks"><tbody>
                {results.radios.items.map((r) => (
                  <tr key={r.id} className="link" onClick={() => api.playRadio(r.id).catch(() => {})}>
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
                {results.sources.items.map((e) => (
                  <tr key={e.uri} className="link" onClick={() => e.is_audio ? playUri(e.uri, e.name) : openSource(e.uri)}>
                    <td><Icon name={e.is_dir ? "folder" : "note"} size={16} /> {e.name}</td>
                    <td className="meta">{e.is_dir ? t("Dossier — ouvrir dans Parcourir") : e.format?.kind === "pcm" ? `${e.format.bits} bits / ${Math.round((e.format.sample_rate ?? 0) / 1000)} kHz` : t("Piste")}</td>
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
              <TrackTable tracks={results.tracks.items} playTrack={playTrack} playAll={playAll} favs={favs} onToggleFav={onToggleFav} />
            </>
          )}
        </div>
        ) : (
          <div className="empty">{t("Recherche…")}</div>
        )
      ) : (
        <>
      <div className="toolbar">
        <div className="seg">
          {([["tracks", "Titres"], ["albums", "Albums"], ["artists", "Artistes"]] as const).map(([t, label]) => (
            <button key={t} className={`seg-btn ${tab === t ? "active" : ""}`} onClick={() => setTab(t)}>{label}</button>
          ))}
        </div>
        <div className="spacer" />
        <button className="btn sm" disabled={scanning} onClick={scan}>{scanning ? t("Scan…") : t("Scanner la source")}</button>
      </div>
      {scanning && scanInfo && (
        <div className="scan-progress">
          <div className="scan-progress-label">
            {scanPhaseKind(scanInfo) === "collect"
              ? t("Découverte des fichiers… ({n})", { n: scanInfo.total })
              : t("Sonde {scanned} / {total}", { scanned: scanInfo.scanned, total: scanInfo.total })}
            {scanInfo.errors > 0 ? ` — ${t("{n} erreur(s)", { n: scanInfo.errors })}` : ""}
          </div>
          <div className="scan-progress-track">
            <div className={`fill${scanPct(scanInfo) === null ? " indeterminate" : ""}`} style={{ width: `${scanPct(scanInfo) ?? 100}%` }} />
          </div>
          {scanInfo.current && <div className="scan-progress-current">{scanInfo.current}</div>}
        </div>
      )}
      {tab === "tracks" && (
        <>
          <TrackTable tracks={tracks ?? []} loading={tracks === null} playTrack={playTrack} playAll={playAll} favs={favs} onToggleFav={onToggleFav} />
          {tracks !== null && tracks.length < tracksTotal && (
            <div className="see-more">
              <button className="btn ghost" disabled={tracksLoading} onClick={() => loadTracksPage(tracks.length)}>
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
        <div className="grid">
          {albums.map((a) => (
            <div key={a.id} className="card" onClick={() => setAlbumDetail({ id: a.id, title: a.title, artist: a.artist })}>
              <div className="cover"><SmartImg local={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.albumImageUrl(a.id)} icon="note" />
                <PinButton on={pins.albums.includes(a.id)} onToggle={() => onTogglePin("album", a.id)} />
                <FavHeart on={favs.albums.includes(a.id)} onToggle={() => onToggleFav("album", a.id)} />
              </div>
              <div className="t">{a.title}</div>
              <div className="s">{a.artist} · {a.track_count} titres · {fmtTime(a.duration_secs)}</div>
            </div>
          ))}
        </div>
      ))}
      {tab === "artists" && (artists === null ? <div className="empty">{t("Chargement…")}</div> : (
        <div className="artist-grid">
          {artists.map((a) => (
            <div key={a.id} className="artist-card" onClick={() => setArtistDetail({ id: a.id, name: a.name })}>
              <div className="artist-cover"><SmartImg local={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.artistImageUrl(a.id)} icon="user" size={52} /></div>
              <div className="artist-name" title={a.name}>{a.name}</div>
              <div className="artist-sub"><FavHeart on={favs.artists.includes(a.id)} onToggle={() => onToggleFav("artist", a.id)} /> {cl(a.album_count, "album", "albums")}</div>
            </div>
          ))}
        </div>
      ))}
        </>
      )}
    </div>
  );
}


export function ArtistView({ id, name, playAll, playTrack, favs, onToggleFav, pins, onTogglePin, onBack, onOpenAlbum }: { id: string; name: string; playAll: (t: Track[]) => void; playTrack: (t: Track) => void; onBack: () => void; onOpenAlbum: (a: { id: string; title: string; artist: string }) => void } & LibProps) {
  const [detail, setDetail] = useState<ArtistDetail | null>(null);
  const [info, setInfo] = useState<ArtistInfo | null>(null);
  useEffect(() => {
    api.artist(id).then(setDetail).catch(() => {});
    api.artistInfo(id).then(setInfo).catch(() => {});
  }, [id]);
  const tracks = detail?.tracks ?? [];
  const albums = detail?.albums ?? [];
  const genres = detail?.genres ?? [];
  const years = detail?.year_min != null && detail?.year_max != null
    ? (detail.year_min === detail.year_max ? `${detail.year_min}` : `${detail.year_min}–${detail.year_max}`)
    : null;
  // métadonnées riches MusicBrainz/Wikipedia (#102)
  const mb = info?.mb ?? null;
  const life = mb && (mb.begin || mb.end) ? [mb.begin, mb.end].filter(Boolean).join("–") : null;
  const similar = info?.similar ?? [];
  const images = info?.images ?? [];
  const normS = (s: string | null | undefined) => (s ?? "").trim().toLowerCase().replace(/\s+/g, " ");
  const disc = (info?.discography ?? []).map((d) => ({
    ...d,
    local: albums.find((a) => normS(a.title) === normS(d.title)) ?? null,
  }));
  return (
    <div>
      <div className="toolbar">
        <button className="btn ghost sm" onClick={onBack}><Icon name="back" size={16} /> {t("Retour")}</button>
        <button className="btn sm" disabled={!tracks.length} onClick={() => playAll(tracks)}><Icon name="play" size={14} filled /> {t("Tout lire")}</button>
        <button className="btn ghost sm" title={t("Instant Mix depuis cet artiste")}
          onClick={() => window.dispatchEvent(new CustomEvent("auris:mix", { detail: { kind: "artist", id } }))}>
          <Icon name="shuffle" size={14} /> {t("Mix")}
        </button>
        <button className="btn ghost sm" title={t("Flow depuis cet artiste")}
          onClick={() => window.dispatchEvent(new CustomEvent("auris:flow", { detail: { kind: "artist", id } }))}>
          <Icon name="wave" size={14} /> {t("Flow")}
        </button>
      </div>
      <div className="artist-head">
        <div className="cover big"><SmartImg local={detail?.cover_url ?? null} fallback={api.artistImageUrl(id)} icon="user" size={44} />
          <FavHeart on={favs.artists.includes(id)} onToggle={() => onToggleFav("artist", id)} />
        </div>
        <div>
          <div className="s" style={{ textTransform: "uppercase", letterSpacing: 1 }}>{t("Artiste")}</div>
          <h1 style={{ margin: "4px 0" }}>{name}</h1>
          <div className="s">
            {cl(albums.length, "album", "albums")} · {cl(tracks.length, "titre", "titres")}
            {years ? ` · ${years}` : ""}
            {detail && detail.duration_secs > 0 ? ` · ${fmtTime(detail.duration_secs)}` : ""}
          </div>
          {mb && (
            <div className="s">
              {[mb.area || mb.country, life, mb.type].filter(Boolean).join(" · ")}
              {mb.rating != null && ` · ★ ${mb.rating.toFixed(1)}/5${mb.rating_count ? ` (${mb.rating_count})` : ""}`}
              {mb.url && <> · <a href={mb.url} target="_blank" rel="noreferrer">{t("MusicBrainz")}</a></>}
            </div>
          )}
          {genres.length > 0 && (
            <div className="chips">{genres.map((g) => <span key={g} className="chip">{g}</span>)}</div>
          )}
          {mb && mb.tags.length > 0 && (
            <div className="chips">{mb.tags.slice(0, 8).map((tg) => <span key={tg.name} className="chip">{tg.name}</span>)}</div>
          )}
        </div>
      </div>
      {(info?.bio ?? detail?.bio) && (
        <div className="bio-row">
          {info?.bio_image && <img className="bio-img" src={info.bio_image} alt="" loading="lazy" />}
          <p className="bio">{info?.bio ?? detail?.bio}</p>
        </div>
      )}
      {images.length > 0 && (
        <>
          <h2>{t("Galerie")}</h2>
          <div className="gallery">{images.map((src, i) => <img key={i} src={src} alt="" loading="lazy" />)}</div>
        </>
      )}
      {similar.length > 0 && (
        <>
          <h2>{t("Artistes similaires")}</h2>
          <div className="chips">
            {similar.map((a) => (
              <button key={a.mbid ?? a.name ?? ""} className="chip chip-btn" title={t("Lancer une radio basée sur {artist}", { artist: a.name ?? "" })}
                onClick={() => a.name && window.dispatchEvent(new CustomEvent("auris:artist-radio", { detail: a.name }))}>
                {a.name}
              </button>
            ))}
          </div>
        </>
      )}
      {albums.length > 0 && (
        <>
          <h2>{t("Albums")}</h2>
          <div className="grid">
            {albums.map((a) => (
              <div key={a.id} className="card" onClick={() => onOpenAlbum({ id: a.id, title: a.title, artist: a.artist })}>
                <div className="cover"><SmartImg local={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.albumImageUrl(a.id)} icon="note" />
                  <PinButton on={pins.albums.includes(a.id)} onToggle={() => onTogglePin("album", a.id)} />
                  <FavHeart on={favs.albums.includes(a.id)} onToggle={() => onToggleFav("album", a.id)} />
                </div>
                <div className="t">{a.title}</div>
                <div className="s">{a.artist}{a.year ? ` · ${a.year}` : ""} · {cl(a.track_count, "titre", "titres")}</div>
              </div>
            ))}
          </div>
        </>
      )}
      {disc.length > 0 && (
        <>
          <h2>{t("Discographie MusicBrainz")}</h2>
          <div className="grid">
            {disc.map((d) => (
              <div key={d.mbid} className="card" style={{ cursor: d.local ? "pointer" : "default" }}
                onClick={() => d.local && onOpenAlbum({ id: d.local.id, title: d.local.title, artist: d.local.artist })}>
                <div className="cover">
                  <SmartImg local={d.local?.cover_track_id ? api.coverUrl(d.local.cover_track_id) : null} fallback={d.cover} icon="note" />
                </div>
                <div className="t">{d.title}{d.local && ` · ${t("dans la bibliothèque")}`}</div>
                <div className="s">{[d.date ? d.date.slice(0, 4) : null, d.primary_type].filter(Boolean).join(" · ")}</div>
              </div>
            ))}
          </div>
        </>
      )}
      <h2>{t("Titres")}</h2>
      <TrackTable tracks={tracks} playTrack={playTrack} playAll={playAll} favs={favs} onToggleFav={onToggleFav} />
    </div>
  );
}

export function AlbumView({ id, title, artist, playAll, playTrack, say, favs, onToggleFav, pins, onTogglePin, onBack }: { id: string; title: string; artist: string; playAll: (t: Track[]) => void; playTrack: (t: Track) => void; say: (m: string) => void; onBack: () => void } & LibProps) {
  const [tracks, setTracks] = useState<Track[]>([]);
  const [cover, setCover] = useState<string | null>(null);
  const [album, setAlbum] = useState<Album | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const load = useCallback(async () => {
    try {
      const r = await fetch(`/api/library/albums/${encodeURIComponent(id)}`);
      if (!r.ok) {
        const j = await r.json().catch(() => null);
        throw new Error(j?.error ?? `HTTP ${r.status}`);
      }
      const j = await r.json();
      setTracks(j.tracks ?? []);
      setCover(j.cover_url ?? null);
      setAlbum(j.album ?? null);
      setErr(null);
    } catch (e) { setErr(e instanceof Error ? e.message : String(e)); }
  }, [id]);
  useEffect(() => { void load(); }, [load]);
  return (
    <div>
      <div className="toolbar">
        <button className="btn ghost sm" onClick={onBack}><Icon name="back" size={16} /> Retour</button>
        <button className="btn sm" onClick={() => tracks.length && playAll(tracks)}><Icon name="play" size={14} filled /> Tout lire</button>
        <button className="btn ghost sm" title={t("Instant Mix depuis cet album")}
          onClick={() => window.dispatchEvent(new CustomEvent("auris:mix", { detail: { kind: "album", id } }))}>
          <Icon name="shuffle" size={14} /> {t("Mix")}
        </button>
        <button className="btn ghost sm" title={t("Flow depuis cet album")}
          onClick={() => window.dispatchEvent(new CustomEvent("auris:flow", { detail: { kind: "album", id } }))}>
          <Icon name="wave" size={14} /> {t("Flow")}
        </button>
        <button className="btn ghost sm" onClick={() => { window.location.href = api.albumExportUrl(id); }}><Icon name="download" size={16} /> Export ZIP</button>
        <button className="btn ghost sm" onClick={async () => {
          try {
            const sh = await api.createShare("album", id);
            const url = api.shareUrl(sh.token);
            await navigator.clipboard?.writeText(url).catch(() => {});
            say(`Lien de partage copié : ${url}`);
          } catch (e) { say(e instanceof Error ? e.message : String(e)); }
        }}><Icon name="share" size={16} /> Partager</button>
      </div>
      <h1>{title} <PinButton on={pins.albums.includes(id)} onToggle={() => onTogglePin("album", id)} /> <FavHeart on={favs.albums.includes(id)} onToggle={() => onToggleFav("album", id)} /></h1>
      <h2 style={{ marginTop: 0 }}>{artist}</h2>
      {album && [album.year, album.label, album.publisher, album.copyright].some((v) => v != null && v !== "") && (
        <div className="s" style={{ marginTop: -10, marginBottom: 10 }}>
          {[album.year, album.label, album.publisher, album.copyright].filter((v) => v != null && v !== "").join(" · ")}
        </div>
      )}
      {err
        ? (<div className="empty">
            <p>{t("Impossible de charger l'album : {e}", { e: err })}</p>
            <button className="btn" onClick={load}><Icon name="refresh" size={16} /> {t("Réessayer")}</button>
          </div>)
        : <TrackTable tracks={tracks} playTrack={playTrack} playAll={playAll} favs={favs} onToggleFav={onToggleFav} albumCover={cover ?? api.albumImageUrl(id)} />}
      {tracks.some((t) => t.composer || t.producer || t.isrc) && (
        <>
          <h2>{t("Crédits")}</h2>
          <table className="tracks">
            <thead><tr><th>#</th><th>{t("Titre")}</th><th>{t("Compositeur")}</th><th>{t("Producteur")}</th><th>ISRC</th></tr></thead>
            <tbody>
              {tracks.filter((t) => t.composer || t.producer || t.isrc).map((t) => (
                <tr key={t.id} className="link" onClick={() => playTrack(t)}>
                  <td className="meta">{t.track_number ?? ""}</td>
                  <td>{t.title}</td>
                  <td>{t.composer ?? ""}</td>
                  <td>{t.producer ?? ""}</td>
                  <td className="meta">{t.isrc ?? ""}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
    </div>
  );
}

/// Vue Favoris (#68) : albums, artistes et titres aimés, résolus côté serveur.
export function FavoritesView({ playTrack, playAll, favs, onToggleFav, pins, onTogglePin, openAlbum, openArtist }: { playTrack: (t: Track) => void; playAll: (t: Track[]) => void; openAlbum: (a: { id: string; title: string; artist: string }) => void; openArtist: (a: { id: string; name: string }) => void } & LibProps) {
  const [data, setData] = useState<FavoritesResolved | null>(null);
  useEffect(() => { api.favoritesResolved().then(setData).catch(() => setData({ tracks: [], albums: [], artists: [] })); }, [favs]);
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
                      <PinButton on onToggle={() => onTogglePin("album", a.id)} />
                      <PinButton on={pins.albums.includes(a.id)} onToggle={() => onTogglePin("album", a.id)} />
                      <FavHeart on onToggle={() => onToggleFav("album", a.id)} />
                    </div>
                    <div className="t">{a.title}</div>
                    <div className="s">{a.artist}{a.year ? ` · ${a.year}` : ""} · {cl(a.track_count, "titre", "titres")}</div>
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
              <TrackTable tracks={data.tracks} favs={favs} onToggleFav={onToggleFav} playTrack={playTrack} playAll={playAll} />
            </>
          )}
        </>
      )}
    </div>
  );
}

