import { Icon } from "../Icon";
import { api, type Album, type Artist, type BrowseEntry, type Facets, type HistoryTrack, type ListenStats, type PlayerState, type Source, type SourceHealth, type Track } from "../api";
import { CoverFlow, type CoverFlowItem } from "../components/CoverFlow";
import { FlowButton } from "../components/FlowButton";
import { uniqueAlbums } from "../coverflow";
import { FacetCard } from "../components/FacetCard";
import { EmptyState } from "../components/EmptyState";
import { FavHeart } from "../components/FavHeart";
import { SmartImg } from "../components/SmartImg";
import { TrackTable } from "../components/TrackTable";
import { t } from "../i18n";
import { nowPlaying, playingProps, playingRow, type NowPlaying } from "../nowPlaying";
import { editorialRails, kindIconName, sourceCardSub } from "../sources";

import { dotClassOf, dotTitleOf } from "../sourcehealth";
import { cl } from "../text";
import { trackCover } from "../player";
import { type Facet, type LibProps, type View } from "./types";
import { useEffect, useLayoutEffect, useMemo, useState } from "react";

/// Une rangée horizontale de grandes cartes (façon Nova/Spotify).
export function Rail({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="rail-sec">
      <h2>{title}</h2>
      <div className="rail">{children}</div>
    </section>
  );
}

/// #83 : rails éditoriaux de l'accueil pour les sources Qobuz actives
/// (albums du moment, sélections de la rédaction, magazine — carrousels
/// façon play.qobuz.com). Un clic ouvre la section dans Parcourir.
function EditorialRails({ sources, onOpen }: { sources: Source[]; onOpen: (uri: string) => void }) {
  const rails = useMemo(() => editorialRails(sources), [sources]);
  const [byUri, setByUri] = useState<Record<string, BrowseEntry[]>>({});
  useEffect(() => {
    let dead = false;
    setByUri({});
    for (const r of rails) {
      api.browse(r.uri)
        .then((es) => { if (!dead) setByUri((m) => ({ ...m, [r.uri]: es })); })
        .catch(() => { if (!dead) setByUri((m) => ({ ...m, [r.uri]: [] })); });
    }
    return () => { dead = true; };
  }, [rails]);
  if (rails.length === 0) return null;
  const multi = new Set(rails.map((r) => r.source.id)).size > 1;
  return (
    <>
      {rails.map((r) => {
        const items = byUri[r.uri];
        if (!items || items.length === 0) return null;
        return (
          <Rail key={r.uri} title={multi ? `${r.source.name} — ${t(r.label)}` : t(r.label)}>
            {items.slice(0, 14).map((e) => (
              <FacetCard key={e.uri} coverUrl={`/api/browse/cover?uri=${encodeURIComponent(e.uri)}`} icon={e.is_dir ? "folder" : "note"} title={e.name}
                sub={e.is_dir ? t("Dossier") : t("Article")}
                onClick={() => onOpen(e.uri)} />
            ))}
          </Rail>
        );
      })}
    </>
  );
}

/// Stats d'écoute (#108) : top titres / artistes / albums sur la période choisie,
/// calculés depuis l'historique d'écoute (`GET /api/listens/stats`).
function ListenStats({ playTrack, current }: { playTrack: (t: Track) => void; current: NowPlaying | null }) {
  const [period, setPeriod] = useState<"7d" | "30d" | "all">("30d");
  const [stats, setStats] = useState<ListenStats | null>(null);
  useEffect(() => {
    let dead = false;
    api.listenStats(period, 8).then((s) => { if (!dead) setStats(s); }).catch(() => {});
    return () => { dead = true; };
  }, [period]);
  if (!stats || stats.total === 0) return null;
  const playing = playingRow(stats.top_tracks.map((tr) => tr.uri), current);
  return (
    <section className="rail-sec">
      <h2 style={{ display: "flex", alignItems: "center", gap: 12, flexWrap: "wrap" }}>
        {t("Stats d'écoute")}
        <div className="seg">
          {([["7d", t("7 j")], ["30d", t("30 j")], ["all", t("Tout")]] as const).map(([p, label]) => (
            <button key={p} className={`seg-btn${period === p ? " active" : ""}`} onClick={() => setPeriod(p)}>{label}</button>
          ))}
        </div>
      </h2>
      <div className="stats-cols">
        <div>
          <h3>{t("Top titres")}</h3>
          {stats.top_tracks.map((tr, i) => (
            <div key={tr.id} {...playingProps(i === playing, "stat-row")} onClick={() => playTrack(tr)} title={t("Lire maintenant")}>
              <span className="stat-name">{tr.title}<span className="dim"> — {tr.artist}</span></span>
              <span className="badge">{cl(tr.count, "écoute", "écoutes")}</span>
            </div>
          ))}
        </div>
        <div>
          <h3>{t("Top artistes")}</h3>
          {stats.top_artists.map((a) => (
            <div key={a.name} className="stat-row">
              <span className="stat-name">{a.name}</span>
              <span className="badge">{cl(a.count, "écoute", "écoutes")}</span>
            </div>
          ))}
        </div>
        <div>
          <h3>{t("Top albums")}</h3>
          {stats.top_albums.map((a) => (
            <div key={`${a.artist}-${a.title}`} className="stat-row">
              <span className="stat-name">{a.title}<span className="dim"> — {a.artist}</span></span>
              <span className="badge">{cl(a.count, "écoute", "écoutes")}</span>
            </div>
          ))}
        </div>
      </div>
    </section>
  );
}

/// Bouton cœur de favori (#68) : `on` = rempli. Le clic ne propage pas (cartes/ lignes cliquables).





export function Home({ state, sources, health, favs, onToggleFav, playTrack, playAll, openSource, openArtist, openAlbum, coverFlow = false, flowActive = false, onStopFlow, onNavigate }: { state: PlayerState | null; sources: Source[]; /** Santé par source (pastille sur les cartes « Vos sources », #172). */ health: Record<string, SourceHealth>; playTrack: (t: Track) => void; playAll: (t: Track[]) => void; openSource: (id: string) => void; openArtist: (a: { id: string; name: string }) => void; openAlbum: (a: { id: string; title: string; artist: string }) => void; /** Cover Flow façon iPod sur l'accueil (thème « classipod », #118). */ coverFlow?: boolean; /** Flow actif (#120) : bouton à bascule (#788). */ flowActive?: boolean; onStopFlow: () => void; /** Navigation inter-vues (état vide #438). */ onNavigate: (v: View) => void } & LibProps) {
  const [albums, setAlbums] = useState<Album[]>([]);
  const [tracks, setTracks] = useState<Track[] | null>(null);
  const [artists, setArtists] = useState<Artist[]>([]);
  const [facets, setFacets] = useState<Facets | null>(null);
  const [history, setHistory] = useState<HistoryTrack[]>([]);
  const [facet, setFacet] = useState<Facet | null>(null);
  useEffect(() => {
    api.albums().then(setAlbums).catch(() => {});
    api.tracksPage({ limit: 20 }).then((r) => setTracks(r.items)).catch(() => {});
    api.artists().then(setArtists).catch(() => {});
    api.facets().then(setFacets).catch(() => {});
    api.history(14).then(setHistory).catch(() => {});
  }, []);

  // Albums du Cover Flow (#118) : albums écoutés récemment, sinon albums récents.
  // Above the facet return: no hook may follow an early return (#986).
  const flowItems: CoverFlowItem[] = useMemo(() => {
    const fromHistory = uniqueAlbums(history).map((a) => ({
      id: a.key,
      title: a.title,
      sub: a.artist,
      img: a.trackId && history.find((x) => x.id === a.trackId)?.has_cover ? api.coverUrl(a.trackId) : null,
    }));
    const base = fromHistory.length > 0 ? fromHistory : albums.slice(0, 14).map((a) => ({
      id: a.id,
      title: a.title,
      sub: `${a.artist}${a.year ? ` · ${a.year}` : ""}`,
      img: a.cover_track_id ? api.coverUrl(a.cover_track_id) : api.albumImageUrl(a.id),
    }));
    return base.slice(0, 20);
  }, [history, albums]);

  if (facet) {
    return (
      <FacetView
        facet={facet}
        playAll={playAll}
        current={nowPlaying(state)}
        favs={favs}
        onToggleFav={onToggleFav}
        onBack={() => setFacet(null)}
        onOpenAlbum={openAlbum}
      />
    );
  }

  const favAlbums = albums.filter((a) => favs.albums.includes(a.id));
  const favArtists = artists.filter((a) => favs.artists.includes(a.id));

  return (
    <div>
      <div className="toolbar">
        <FlowButton active={flowActive} onStop={onStopFlow} />
      </div>
      {coverFlow && flowItems.length > 0 && (
        <section className="cf-section">
          <h2>{t("Cover Flow")}</h2>
          <CoverFlow items={flowItems} onOpen={(it) => {
            const a = albums.find((x) => x.id === it.id);
            if (a) openAlbum({ id: a.id, title: a.title, artist: a.artist });
            else {
              const tr = history.find((x) => (x.album || x.title) === it.id);
              if (tr) playTrack(tr);
            }
          }} />
        </section>
      )}
      {state?.current && (
        <Rail title={t("En lecture")}>
          <div className="card" onClick={() => playTrack(state.current!)}>
            <div className="cover"><SmartImg local={trackCover(state.current)} icon="note" size={44} />
              <FavHeart on={favs.tracks.includes(state.current.id)} onToggle={() => onToggleFav("track", state.current!.id)} />
            </div>
            <div className="t">{state.current.title}</div>
            <div className="s">{state.current.artist} — {state.current.album}</div>
          </div>
        </Rail>
      )}
      <Rail title={t("Vos sources")}>
        {sources.map((s) => (
          <FacetCard key={s.id} coverUrl={null} icon={kindIconName(s.kind)} title={s.name} tile
            sub={`${sourceCardSub(s)}${s.enabled ? "" : ` · ${t("désactivée")}`}`}
            dot={<span className={`dot ${dotClassOf(s.enabled, health[s.id])}`} title={dotTitleOf(s.enabled, health[s.id])} />}
            onClick={() => openSource(s.id)} />
        ))}
        {sources.length === 0 && <EmptyState icon="server" title={t("Aucune source")} desc={t("Ajoutez un NAS, un partage réseau ou un disque USB depuis la vue Sources.")} actions={<button className="btn" onClick={() => onNavigate("sources")}><Icon name="plus" size={16} /> {t("Ajouter une source")}</button>} />}
      </Rail>
      <EditorialRails sources={sources} onOpen={openSource} />
      {history.length > 0 && (
        <Rail title={t("Écoutés récemment")}>
          {history.map((tr) => (
            <FacetCard key={`${tr.id}-${tr.last_played}`} coverUrl={tr.has_cover ? api.coverUrl(tr.id) : null} icon="note" title={tr.title}
              sub={`${tr.artist} — ${tr.album}`}
              fav={favs.tracks.includes(tr.id)}
              onToggleFav={() => onToggleFav("track", tr.id)}
              onClick={() => playTrack(tr)} />
          ))}
        </Rail>
      )}
      <ListenStats playTrack={playTrack} current={nowPlaying(state)} />
      {favAlbums.length > 0 && (
        <Rail title={t("Favoris")}>
          {favAlbums.slice(0, 14).map((a) => (
            <FacetCard key={a.id} coverUrl={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.albumImageUrl(a.id)} icon="note" title={a.title}
              sub={`${a.artist}${a.year ? ` · ${a.year}` : ""}`}
              fav onToggleFav={() => onToggleFav("album", a.id)}
              onClick={() => openAlbum({ id: a.id, title: a.title, artist: a.artist })} />
          ))}
        </Rail>
      )}
      {facets && facets.genres.length > 0 && (
        <Rail title={t("Genres")}>
          {facets.genres.slice(0, 14).map((g) => (
            <FacetCard key={g.name} coverUrl={g.cover_url} icon="note" title={g.name}
              sub={cl(g.track_count, "titre", "titres")}
              onClick={() => setFacet({ kind: "genre", name: g.name })} />
          ))}
        </Rail>
      )}
      {facets && facets.decades.length > 0 && (
        <Rail title={t("Décennies")}>
          {facets.decades.slice(0, 10).map((d) => (
            <FacetCard key={d.decade} coverUrl={d.cover_url} icon="alarm" title={t("Années {y}", { y: d.decade })}
              sub={cl(d.track_count, "titre", "titres")}
              onClick={() => setFacet({ kind: "decade", decade: d.decade })} />
          ))}
        </Rail>
      )}
      {artists.length > 0 && (
        <Rail title={t("Artistes")}>
          {artists.slice(0, 14).map((a) => (
            <FacetCard key={a.id} coverUrl={null} fallback={api.artistImageUrl(a.id)} icon="user" title={a.name} round
              sub={cl(a.album_count, "album", "albums")}
              fav={favs.artists.includes(a.id)}
              onToggleFav={() => onToggleFav("artist", a.id)}
              onClick={() => openArtist({ id: a.id, name: a.name })} />
          ))}
        </Rail>
      )}
      <Rail title={t("Albums récents")}>
        {albums.slice(0, 14).map((a) => (
          <FacetCard key={a.id} coverUrl={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.albumImageUrl(a.id)} icon="note" title={a.title}
            sub={`${a.artist}${a.year ? ` · ${a.year}` : ""}`}
            fav={favs.albums.includes(a.id)}
            onToggleFav={() => onToggleFav("album", a.id)}
            onClick={() => openAlbum({ id: a.id, title: a.title, artist: a.artist })} />
        ))}
        {albums.length === 0 && <div className="empty">{t("Scannez une source pour remplir la bibliothèque.")}</div>}
      </Rail>
      {favArtists.length > 0 && (
        <Rail title={t("Artistes favoris")}>
          {favArtists.slice(0, 14).map((a) => (
            <FacetCard key={a.id} coverUrl={null} icon="group" title={a.name} round
              sub={cl(a.album_count, "album", "albums")}
              fav onToggleFav={() => onToggleFav("artist", a.id)}
              onClick={() => openArtist({ id: a.id, name: a.name })} />
          ))}
        </Rail>
      )}
      <h2>{t("Titres récents")}</h2>
      <TrackTable tracks={tracks ?? []} loading={tracks === null} current={nowPlaying(state)} favs={favs} onToggleFav={onToggleFav} playAll={playAll} />
    </div>
  );
}

/// Vue d'une facette (genre ou décennie) : en-tête + albums concernés + titres.
export function FacetView({ facet, playAll, current, favs, onToggleFav, onBack, onOpenAlbum }: { facet: Facet; playAll: (t: Track[]) => void; current?: NowPlaying | null; onBack: () => void; onOpenAlbum: (a: { id: string; title: string; artist: string }) => void } & LibProps) {
  const [tracks, setTracks] = useState<Track[] | null>(null);
  const [albums, setAlbums] = useState<Album[]>([]);
  const [error, setError] = useState<string | null>(null);
  const title = facet.kind === "genre" ? facet.name : t("Années {y}", { y: facet.decade });
  // The view opens at its top, not where the home page was scrolled: a list
  // served by the cache comes too fast for the short loading view to reset it.
  useLayoutEffect(() => { document.querySelector(".content")?.scrollTo(0, 0); }, [facet]);
  useEffect(() => {
    setTracks(null);
    setError(null);
    api.tracks(facet.kind === "genre" ? facet.name : undefined, facet.kind === "decade" ? facet.decade : undefined)
      .then(setTracks).catch((e) => setError(e instanceof Error ? e.message : String(e)));
    api.albums().then(setAlbums).catch(() => {});
  }, [facet]);
  const keys = new Set((tracks ?? []).map((t) => `${t.album_artist}|${t.album}`.toLowerCase()));
  const facetAlbums = albums.filter((a) => keys.has(`${a.artist}|${a.title}`.toLowerCase()));
  const coverTrack = (tracks ?? []).find((t) => t.has_cover);
  return (
    <div>
      <div className="toolbar">
        <button className="btn ghost sm" onClick={onBack}><Icon name="back" size={16} /> {t("Retour")}</button>
        <button className="btn sm" disabled={!tracks?.length} onClick={() => tracks && playAll(tracks)}><Icon name="play" size={14} filled /> {t("Tout lire")}</button>
      </div>
      <div className="artist-head">
        <div className="cover big"><SmartImg local={coverTrack ? api.coverUrl(coverTrack.id) : null} fallback={facetAlbums[0] ? api.albumImageUrl(facetAlbums[0].id) : null} icon="note" /></div>
        <div>
          <div className="s" style={{ textTransform: "uppercase", letterSpacing: 1 }}>{facet.kind === "genre" ? t("Genre") : t("Décennie")}</div>
          <h1 style={{ margin: "4px 0" }}>{title}</h1>
          {!error && <div className="s">{cl(facetAlbums.length, "album", "albums")} · {cl(tracks?.length ?? 0, "titre", "titres")}</div>}
        </div>
      </div>
      {facetAlbums.length > 0 && (
        <>
          <h2>{t("Albums")}</h2>
          <div className="grid">
            {facetAlbums.map((a) => (
              <div key={a.id} className="card" onClick={() => onOpenAlbum({ id: a.id, title: a.title, artist: a.artist })}>
                <div className="cover"><SmartImg local={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.albumImageUrl(a.id)} icon="note" />
                  <FavHeart on={favs.albums.includes(a.id)} onToggle={() => onToggleFav("album", a.id)} />
                </div>
                <div className="t">{a.title}</div>
                <div className="s">{a.artist}{a.year ? ` · ${a.year}` : ""} · {cl(a.track_count, "titre", "titres")}</div>
              </div>
            ))}
          </div>
        </>
      )}
      <h2>{t("Titres")}</h2>
      {error ? <div className="empty">{t("Impossible de charger les titres : {e}", { e: error })}</div> : tracks === null ? <div className="empty">{t("Chargement…")}</div> : <TrackTable tracks={tracks} current={current} playAll={playAll} favs={favs} onToggleFav={onToggleFav} />}
    </div>
  );
}

