import { Icon } from "../Icon";
import { NO_ARCHIVE_FILTERS, archiveFiltersActive, archiveParams, type ArchiveFilters } from "../archiveFilters";
import { api, type BrowseEntry, type SearchResults, type Source, type Track } from "../api";
import { rememberName } from "../browseNames";
import { ArchiveFiltersModal } from "../components/ArchiveFiltersModal";
import { EmptyState } from "../components/EmptyState";
import { FavHeart } from "../components/FavHeart";
import { SmartImg } from "../components/SmartImg";
import { TrackTable } from "../components/TrackTable";
import { t } from "../i18n";
import { playingProps, playingRow, type NowPlaying } from "../nowPlaying";
import { archiveItemId, sourceBadge, sourceIdFromUri } from "../sources";
import { CATS, CAT_LABEL, catTotal, effectiveCat, filterFormat, groupEntriesBySource, sortBy, sourceRowLabel, toTriple, totalOf, trackFormats, type SearchCat, type SortKey } from "../searchSort";
import { saveSearch, takeSearch } from "../searchResume";
import { cl } from "../text";
import { isSpotifyLink } from "../spotifyLink";
import { SpotifyHeader } from "../components/SpotifyHeader";
import type { LibProps } from "./types";
import type { Say } from "../components/Toast";
import { useEffect, useRef, useState } from "react";

/// Page « Recherche » v2 (#477, façon Nova/1337x) : barre compacte (le titre est
/// dans la topbar, plus de h1 redondant), chips de catégories avec compteurs,
/// filtres (source, format) + tri (pertinence/titre/artiste/durée) et compteur
/// de résultats. Les résultats restent groupés par type avec « voir plus ».

const CAP = 5;

export function SearchView({ sources, q0, nonce, current, playAll, playUri, act, say, openAlbum, openArtist, openSource, favs, onToggleFav }: {
  sources: Source[];
  q0: string;
  nonce: number;
  current?: NowPlaying | null;
  playAll: (ts: Track[]) => void;
  playUri: (u: string, title?: string) => void;
  act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>;
  say: Say;
  openAlbum: (a: { id: string; title: string; artist: string }) => void;
  openArtist: (a: { id: string; name: string }) => void;
  openSource: (uri: string) => void;
} & LibProps) {
  // #671: back from an item opened in the results, the search comes back as it was.
  const [restored] = useState(takeSearch);
  const [q, setQ] = useState(restored?.q ?? q0);
  const [src, setSrc] = useState(restored?.src ?? "");
  const [cat, setCat] = useState<SearchCat>(restored?.cat ?? "all");
  const [sort, setSort] = useState<SortKey>(restored?.sort ?? "pertinence");
  const [fmt, setFmt] = useState(restored?.fmt ?? "all");
  const [ia, setIa] = useState<ArchiveFilters>(restored?.ia ?? NO_ARCHIVE_FILTERS);
  const [iaOpen, setIaOpen] = useState(false);
  const [results, setResults] = useState<SearchResults | null>(restored?.results ?? null);
  const [spotify, setSpotify] = useState<Awaited<ReturnType<typeof api.spotifyResolve>> | null>(null);
  const [loading, setLoading] = useState(false);
  const [expanded, setExpanded] = useState<Record<string, boolean>>(restored?.expanded ?? {});
  const skipMountSearch = useRef(!!restored);
  useEffect(() => {
    if (restored) document.querySelector(".content")?.scrollTo(0, restored.scrollTop);
  }, [restored]);
  const openItem = (uri: string, name: string) => {
    rememberName(uri, name); // #1135: the address of an album only has its id
    saveSearch({ q, src, cat, sort, fmt, ia, results, expanded, scrollTop: document.querySelector(".content")?.scrollTop ?? 0 });
    openSource(uri);
  };

  // #755: advanced filters, offered when the search targets archive.org.
  const archiveSearch = sources.find((s) => s.id === src)?.kind === "archive";
  const run = (query: string, source: string, filters: ArchiveFilters = ia) => {
    setSpotify(null);
    if (!query.trim()) { setResults(null); return; }
    setLoading(true);
    if (isSpotifyLink(query)) {
      setResults(null);
      api.spotifyResolve(query)
        .then(setSpotify)
        .catch((e) => say(e instanceof Error ? e.message : String(e), "error"))
        .finally(() => setLoading(false));
      return;
    }
    setCat("all");
    setFmt("all");
    api.search(query.trim(), source || undefined, sources.find((s) => s.id === source)?.kind === "archive" ? archiveParams(filters) : {})
      .then(setResults)
      .catch((e) => say(e instanceof Error ? e.message : String(e), "error"))
      .finally(() => setLoading(false));
  };

  // Une recherche lancée depuis la topbar (nonce) arrive ici ; au montage,
  // une requête déjà saisie est relancée.
  useEffect(() => {
    if (skipMountSearch.current) { skipMountSearch.current = false; return; }
    setQ(q0);
    run(q0, "");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nonce]);

  // Bouton dé : requête aléatoire = titre d'une piste locale au hasard.
  const dice = async () => {
    try {
      const tracks = await api.tracks();
      if (!tracks.length) return;
      const pick = tracks[Math.floor(Math.random() * tracks.length)];
      setQ(pick.title);
      run(pick.title, src);
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
  };

  const enabled = sources.filter((s) => s.enabled);
  const total = !results ? 0 : totalOf(results);

  // Catégorie effective (retombe sur « all » si le groupe choisi est vide)
  // et visibilité d'un groupe sous ce filtre.
  const eff = results ? effectiveCat(results, cat) : "all";
  const show = (c: string) => eff === "all" || eff === c;

  // Items triés (et filtrés par format pour les titres).
  const sortedArtists = results ? sortBy(results.artists.items, sort, (a) => toTriple("artists", a)) : [];
  const sortedAlbums = results ? sortBy(results.albums.items, sort, (a) => toTriple("albums", a)) : [];
  const sortedPlaylists = results ? sortBy(results.playlists.items, sort, (p) => toTriple("playlists", p)) : [];
  const sortedRadios = results?.radios ? sortBy(results.radios.items, sort, (r) => toTriple("radios", r)) : [];
  const sortedSources = results?.sources ? sortBy(results.sources.items, sort, (e) => toTriple("sources", e)) : [];
  const sourceGroups = results?.sources
    ? groupEntriesBySource(results.sources.items, sources).map((g) => ({
        ...g,
        items: sortBy(g.items, sort, (e) => toTriple("sources", e)),
      }))
    : [];
  const groupedSources = src === "" && sourceGroups.length > 1;
  const sortedTracks = results ? sortBy(filterFormat(results.tracks.items, fmt), sort, (t) => toTriple("tracks", t)) : [];
  const fmts = results ? trackFormats(results.tracks.items) : [];

  // Compteur affiché : total de la catégorie visible (après filtre de format
  // pour les titres).
  const visibleCount = !results ? 0
    : eff === "all" ? totalOf(results)
    : eff === "tracks" ? filterFormat(results.tracks.items, fmt).length
    : catTotal(results, eff);
  const countText = visibleCount === 1
    ? t("1 résultat pour « {q} »", { q: q.trim() })
    : t("{n} résultats pour « {q} »", { n: visibleCount, q: q.trim() });

  const moreBtn = (k: string, items: number, totalN: number) => {
    if (expanded[k] || (items <= CAP && totalN <= CAP)) return null;
    return (
      <div className="more-row">
        <button className="btn ghost sm" onClick={() => setExpanded((e) => ({ ...e, [k]: true }))}>
          {t("Voir plus ({n} restantes)", { n: Math.max(totalN, items) - CAP })}
        </button>
      </div>
    );
  };

  const renderSourceRow = (e: BrowseEntry, i: number, list: BrowseEntry[]) => {
    const playing = i === playingRow(list.map((x) => x.uri), current);
    const badge = sourceBadge(sourceIdFromUri(e.uri), sources);
    const label = badge ? (badge.id === "local" && !sources.some((s) => s.id === "local") ? t("Dossier local") : badge.name) : "";
    // #833 : artiste/album/durée depuis les meta de la source quand présents.
    const row = sourceRowLabel(e);
    return (
      <tr key={e.uri} {...playingProps(playing, "link")} onClick={() => e.is_audio ? playUri(e.uri, e.name) : openItem(e.uri, e.name)}>
        <td>
          {badge && <span className="src-badge" role="img" title={label} aria-label={label}><Icon name={badge.icon} size={14} /></span>}
          <Icon name={e.is_dir ? "folder" : "note"} size={16} /> {row.title}
        </td>
        <td className="meta">{row.sub}</td>
        <td>{archiveItemId(e.uri) && (
          <button className="icon-btn" title={t("Ouvrir dans archive.org")} onClick={(ev) => { ev.stopPropagation(); window.open(`https://archive.org/details/${archiveItemId(e.uri)}`, "_blank", "noopener"); }}><Icon name="globe" size={16} /></button>
        )}</td>
      </tr>
    );
  };

  return (
    <div>
      {/* Le titre de la vue est affiché par la topbar (.topbar-title) : plus de h1 redondant (#477). */}
      <div className="search-hero">
        <input type="text" aria-label={t("Rechercher")} placeholder={t("Titre, album, artiste, radio…")} value={q}
          autoFocus
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && run(q, src)} />
        <button className="icon-btn" title={t("Recherche aléatoire")} onClick={dice}><Icon name="shuffle" size={18} /></button>
        <button className="icon-btn search-go" aria-label={t("Rechercher")} title={t("Rechercher")} onClick={() => run(q, src)}><Icon name="search" size={16} /></button>
      </div>
      {enabled.length > 0 && (
        <div className="chips">
          <button className={`chip chip-btn ${src === "" ? "active" : ""}`} onClick={() => { setSrc(""); run(q, ""); }}>{t("Toutes les sources")}</button>
          {enabled.map((s) => (
            <button key={s.id} className={`chip chip-btn ${src === s.id ? "active" : ""}`} onClick={() => { setSrc(s.id); run(q, s.id); }}>{s.name}</button>
          ))}
        </div>
      )}
      {archiveSearch && (
        <div className="search-filters">
          <button className={`btn ghost sm ${archiveFiltersActive(ia) ? "active" : ""}`} onClick={() => setIaOpen(true)}>
            <Icon name="sliders" size={14} /> {t("Filtres archive.org")}{archiveFiltersActive(ia) ? " •" : ""}
          </button>
        </div>
      )}
      {iaOpen && <ArchiveFiltersModal initial={ia} onClose={() => setIaOpen(false)} onApply={(f) => { setIa(f); setIaOpen(false); run(q, src, f); }} />}
      {loading && <div className="empty">{t("Recherche…")}</div>}
      {!loading && spotify && (
        <div>
          <SpotifyHeader res={spotify} />
          {/* #872 : la sonde Spotify (extraits 30 s) est joignable depuis ici —
              probe_uri est renvoyé par /api/spotify/resolve quand une source
              spotifyprobe active existe ; openItem l'ouvre dans Parcourir. */}
          <div className="search-filters">
            {spotify.tracks.length > 0 && (
              <button className="btn sm" onClick={() => playAll(spotify.tracks)}>
                <Icon name="play" size={14} filled /> {t("Tout lire")}
              </button>
            )}
            {spotify.probe_uri && (
              <button className="btn ghost sm" onClick={() => spotify.probe_uri && openItem(spotify.probe_uri, spotify.name)}>
                <Icon name="spotify" size={14} /> {t("Écouter les extraits 30 s")}
              </button>
            )}
          </div>
          {spotify.tracks.length === 0
            ? <EmptyState icon="search" title={t("Aucun résultat pour « {q} »", { q: q.trim() })} desc={t("Essayez un autre mot-clé, un artiste ou une autre source.")} />
            : <TrackTable tracks={spotify.tracks} current={current} playAll={playAll} favs={favs} onToggleFav={onToggleFav} sources={sources} />}
        </div>
      )}
      {!loading && results && total === 0 && <EmptyState icon="search" title={t("Aucun résultat pour « {q} »", { q: q.trim() })} desc={t("Essayez un autre mot-clé, un artiste ou une autre source.")} />}
      {!loading && results && total > 0 && (
        <div>
          <div className="cat-chips">
            {CATS.filter((c) => c === "all" || catTotal(results, c) > 0).map((c) => (
              <button key={c} className={`chip chip-btn ${eff === c ? "active" : ""}`} onClick={() => setCat(c)}>
                {c === "all" ? `${t("Tous")} (${totalOf(results)})` : `${t(CAT_LABEL[c as Exclude<SearchCat, "all">])} (${catTotal(results, c)})`}
              </button>
            ))}
          </div>
          <div className="search-filters">
            <label className="filter-label">{t("Trier par :")}
              <select className="sort-select" aria-label={t("Trier par :")} value={sort} onChange={(e) => setSort(e.target.value as SortKey)}>
                <option value="pertinence">{t("Pertinence")}</option>
                <option value="titre">{t("Titre A→Z")}</option>
                <option value="artiste">{t("Artiste A→Z")}</option>
                <option value="duree">{t("Durée décroissante")}</option>
              </select>
            </label>
            {show("tracks") && fmts.length > 0 && (
              <label className="filter-label">{t("Format :")}
                <select className="format-select" aria-label={t("Format :")} value={fmt} onChange={(e) => setFmt(e.target.value)}>
                  <option value="all">{t("Tous les formats")}</option>
                  {fmts.map((f) => <option key={f} value={f}>{f.toUpperCase()}</option>)}
                </select>
              </label>
            )}
            <span className="result-count">{countText}</span>
          </div>
          {show("artists") && results.artists.items.length > 0 && (
            <>
              <h2>{t("Artistes")} ({results.artists.total})</h2>
              <table className="tracks"><tbody>
                {sortedArtists.slice(0, expanded.artists ? undefined : CAP).map((a) => (
                  <tr key={a.id} className="link" onClick={() => openArtist({ id: a.id, name: a.name })}>
                    <td>{a.name}</td>
                    <td className="meta"><FavHeart on={favs.artists.includes(a.id)} onToggle={() => onToggleFav("artist", a.id)} /> {cl(a.album_count, "album", "albums")}</td>
                  </tr>
                ))}
              </tbody></table>
              {moreBtn("artists", sortedArtists.length, results.artists.total)}
            </>
          )}
          {show("albums") && results.albums.items.length > 0 && (
            <>
              <h2>{t("Albums")} ({results.albums.total})</h2>
              <div className="grid">
                {sortedAlbums.slice(0, expanded.albums ? undefined : CAP).map((a) => (
                  <div key={a.id} className="card" onClick={() => openAlbum({ id: a.id, title: a.title, artist: a.artist })}>
                    <div className="cover"><SmartImg local={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.albumImageUrl(a.id)} icon="note" />
                      <FavHeart on={favs.albums.includes(a.id)} onToggle={() => onToggleFav("album", a.id)} />
                    </div>
                    <div className="t">{a.title}</div>
                    <div className="s">{a.artist} · {cl(a.track_count, "titre", "titres")}</div>
                  </div>
                ))}
              </div>
              {moreBtn("albums", sortedAlbums.length, results.albums.total)}
            </>
          )}
          {show("playlists") && results.playlists.items.length > 0 && (
            <>
              <h2>{t("Listes de lecture")} ({results.playlists.total})</h2>
              <table className="tracks"><tbody>
                {sortedPlaylists.slice(0, expanded.playlists ? undefined : CAP).map((p) => (
                  <tr key={p.id} className="link" onClick={() => { void act(() => api.playPlaylist(p.id), p.name); }}>
                    <td><Icon name="playlist" size={16} /> {p.name}</td>
                    <td className="meta">{cl(p.track_ids.length, "titre", "titres")}</td>
                  </tr>
                ))}
              </tbody></table>
              {moreBtn("playlists", sortedPlaylists.length, results.playlists.total)}
            </>
          )}
          {show("radios") && results.radios && results.radios.items.length > 0 && (
            <>
              <h2>{t("Radios")} ({results.radios.total})</h2>
              <table className="tracks"><tbody>
                {sortedRadios.slice(0, expanded.radios ? undefined : CAP).map((r, i) => (
                  <tr key={r.id} {...playingProps(i === playingRow(sortedRadios.map((x) => x.url), current), "link")} onClick={() => api.playRadio(r.id).catch(() => {})}>
                    <td><Icon name="radio" size={16} /> {r.name}</td>
                    <td className="meta">{r.origin === "favorite" ? t("Favori") : r.origin === "builtin" ? t("Intégrée") : t("Source")}</td>
                  </tr>
                ))}
              </tbody></table>
              {moreBtn("radios", sortedRadios.length, results.radios.total)}
            </>
          )}
          {show("sources") && results.sources && results.sources.items.length > 0 && (
            <>
              <h2>{t("Sources externes")} ({results.sources.total})</h2>
              {groupedSources ? (
                sourceGroups.map((g) => {
                  const key = `sources:${g.id}`;
                  const gLabel = g.name || t("Source");
                  return (
                    <div key={g.id || "_other"} className="source-group">
                      <h3 className="source-group-head">
                        <Icon name={g.icon} size={16} />
                        <span>{gLabel}</span>
                        <span className="source-group-count">({g.items.length})</span>
                      </h3>
                      <table className="tracks"><tbody>
                        {g.items.slice(0, expanded[key] ? undefined : CAP).map(renderSourceRow)}
                      </tbody></table>
                      {moreBtn(key, g.items.length, g.items.length)}
                    </div>
                  );
                })
              ) : (
                <>
                  <table className="tracks"><tbody>
                    {sortedSources.slice(0, expanded.sources ? undefined : CAP).map(renderSourceRow)}
                  </tbody></table>
                  {moreBtn("sources", sortedSources.length, results.sources.total)}
                </>
              )}
            </>
          )}
          {show("tracks") && results.tracks.items.length > 0 && (
            <>
              <h2>{t("Titres")} ({results.tracks.total})</h2>
              <TrackTable tracks={sortedTracks.slice(0, expanded.tracks ? undefined : CAP)} current={current} playAll={playAll} favs={favs} onToggleFav={onToggleFav} sources={sources} />
              {moreBtn("tracks", sortedTracks.length, results.tracks.total)}
            </>
          )}
        </div>
      )}
    </div>
  );
}
