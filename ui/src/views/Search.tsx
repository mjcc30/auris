import { Icon } from "../Icon";

import { api, type SearchResults, type Source, type Track } from "../api";

import { EmptyState } from "../components/EmptyState";
import { FavHeart, PinButton } from "../components/FavHeart";

import { SmartImg } from "../components/SmartImg";

import { TrackTable } from "../components/TrackTable";

import { t } from "../i18n";

import { archiveItemId } from "../sources";

import { cl } from "../text";

import type { LibProps } from "./types";

import { useEffect, useState } from "react";

/// Page « Recherche » dédiée façon Nova (#429) : grand champ + bouton dé
/// (requête aléatoire tirée d'une piste locale) + chips de sources,
/// résultats groupés par type avec compteurs et « voir plus ».

const CAP = 5;

export function SearchView({ sources, q0, nonce, playTrack, playAll, playUri, act, say, openAlbum, openArtist, openSource, favs, onToggleFav, pins, onTogglePin }: {
  sources: Source[];
  q0: string;
  nonce: number;
  playTrack: (t: Track) => void;
  playAll: (ts: Track[]) => void;
  playUri: (u: string, title?: string) => void;
  act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>;
  say: (m: string) => void;
  openAlbum: (a: { id: string; title: string; artist: string }) => void;
  openArtist: (a: { id: string; name: string }) => void;
  openSource: (uri: string) => void;
} & LibProps) {
  const [q, setQ] = useState(q0);
  const [src, setSrc] = useState("");
  const [results, setResults] = useState<SearchResults | null>(null);
  const [loading, setLoading] = useState(false);
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});

  const run = (query: string, source: string) => {
    if (!query.trim()) { setResults(null); return; }
    setLoading(true);
    api.search(query.trim(), source || undefined)
      .then(setResults)
      .catch((e) => say(e instanceof Error ? e.message : String(e)))
      .finally(() => setLoading(false));
  };

  // Une recherche lancée depuis la topbar (nonce) arrive ici ; au montage,
  // une requête déjà saisie est relancée.
  useEffect(() => {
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
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
  };

  const enabled = sources.filter((s) => s.enabled);
  const total = !results ? 0
    : results.tracks.total + results.albums.total + results.artists.total + results.playlists.total
      + (results.radios?.total ?? 0) + (results.sources?.total ?? 0);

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

  return (
    <div>
      <h1>{t("Recherche")}</h1>
      <div className="search-hero">
        <Icon name="search" size={22} />
        <input type="text" aria-label={t("Rechercher")} placeholder={t("Rechercher un titre, un album, un artiste…")} value={q}
          autoFocus
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && run(q, src)} />
        <button className="icon-btn" title={t("Recherche aléatoire")} onClick={dice}><Icon name="shuffle" size={20} /></button>
        <button className="btn sm" onClick={() => run(q, src)}>{t("Rechercher")}</button>
      </div>
      {enabled.length > 0 && (
        <div className="chips">
          <button className={`chip chip-btn ${src === "" ? "active" : ""}`} onClick={() => { setSrc(""); run(q, ""); }}>{t("Toutes les sources")}</button>
          {enabled.map((s) => (
            <button key={s.id} className={`chip chip-btn ${src === s.id ? "active" : ""}`} onClick={() => { setSrc(s.id); run(q, s.id); }}>{s.name}</button>
          ))}
        </div>
      )}
      {loading && <div className="empty">{t("Recherche…")}</div>}
      {!loading && results && total === 0 && <EmptyState icon="search" title={t("Aucun résultat pour « {q} »", { q: q.trim() })} desc={t("Essayez un autre mot-clé, un artiste ou une autre source.")} />}
      {!loading && results && total > 0 && (
        <div>
          {results.artists.items.length > 0 && (
            <>
              <h2>{t("Artistes")} ({results.artists.total})</h2>
              <table className="tracks"><tbody>
                {results.artists.items.slice(0, expanded.artists ? undefined : CAP).map((a) => (
                  <tr key={a.id} className="link" onClick={() => openArtist({ id: a.id, name: a.name })}>
                    <td>{a.name}</td>
                    <td className="meta"><FavHeart on={favs.artists.includes(a.id)} onToggle={() => onToggleFav("artist", a.id)} /> {cl(a.album_count, "album", "albums")}</td>
                  </tr>
                ))}
              </tbody></table>
              {moreBtn("artists", results.artists.items.length, results.artists.total)}
            </>
          )}
          {results.albums.items.length > 0 && (
            <>
              <h2>{t("Albums")} ({results.albums.total})</h2>
              <div className="grid">
                {results.albums.items.slice(0, expanded.albums ? undefined : CAP).map((a) => (
                  <div key={a.id} className="card" onClick={() => openAlbum({ id: a.id, title: a.title, artist: a.artist })}>
                    <div className="cover"><SmartImg local={a.cover_track_id ? api.coverUrl(a.cover_track_id) : null} fallback={api.albumImageUrl(a.id)} icon="note" />
                      <PinButton on={pins.albums.includes(a.id)} onToggle={() => onTogglePin("album", a.id)} />
                      <FavHeart on={favs.albums.includes(a.id)} onToggle={() => onToggleFav("album", a.id)} />
                    </div>
                    <div className="t">{a.title}</div>
                    <div className="s">{a.artist} · {cl(a.track_count, "titre", "titres")}</div>
                  </div>
                ))}
              </div>
              {moreBtn("albums", results.albums.items.length, results.albums.total)}
            </>
          )}
          {results.playlists.items.length > 0 && (
            <>
              <h2>{t("Listes de lecture")} ({results.playlists.total})</h2>
              <table className="tracks"><tbody>
                {results.playlists.items.slice(0, expanded.playlists ? undefined : CAP).map((p) => (
                  <tr key={p.id} className="link" onClick={() => { void act(() => api.playPlaylist(p.id), p.name); }}>
                    <td><Icon name="playlist" size={16} /> {p.name}</td>
                    <td className="meta"><PinButton on={pins.playlists.includes(p.id)} onToggle={() => onTogglePin("playlist", p.id)} /> {cl(p.track_ids.length, "titre", "titres")}</td>
                  </tr>
                ))}
              </tbody></table>
              {moreBtn("playlists", results.playlists.items.length, results.playlists.total)}
            </>
          )}
          {results.radios && results.radios.items.length > 0 && (
            <>
              <h2>{t("Radios")} ({results.radios.total})</h2>
              <table className="tracks"><tbody>
                {results.radios.items.slice(0, expanded.radios ? undefined : CAP).map((r) => (
                  <tr key={r.id} className="link" onClick={() => api.playRadio(r.id).catch(() => {})}>
                    <td><Icon name="radio" size={16} /> {r.name}</td>
                    <td className="meta">{r.origin === "favorite" ? t("Favori") : r.origin === "builtin" ? t("Intégrée") : t("Source")}</td>
                  </tr>
                ))}
              </tbody></table>
              {moreBtn("radios", results.radios.items.length, results.radios.total)}
            </>
          )}
          {results.sources && results.sources.items.length > 0 && (
            <>
              <h2>{t("Sources externes")} ({results.sources.total})</h2>
              <table className="tracks"><tbody>
                {results.sources.items.slice(0, expanded.sources ? undefined : CAP).map((e) => (
                  <tr key={e.uri} className="link" onClick={() => e.is_audio ? playUri(e.uri, e.name) : openSource(e.uri)}>
                    <td><Icon name={e.is_dir ? "folder" : "note"} size={16} /> {e.name}</td>
                    <td className="meta">{e.is_dir ? t("Dossier — ouvrir dans Parcourir") : t("Piste")}</td>
                    <td>{archiveItemId(e.uri) && (
                      <button className="icon-btn" title={t("Ouvrir dans archive.org")} onClick={(ev) => { ev.stopPropagation(); window.open(`https://archive.org/details/${archiveItemId(e.uri)}`, "_blank", "noopener"); }}><Icon name="globe" size={16} /></button>
                    )}</td>
                  </tr>
                ))}
              </tbody></table>
              {moreBtn("sources", results.sources.items.length, results.sources.total)}
            </>
          )}
          {results.tracks.items.length > 0 && (
            <>
              <h2>{t("Titres")} ({results.tracks.total})</h2>
              <TrackTable tracks={results.tracks.items.slice(0, expanded.tracks ? undefined : CAP)} playTrack={playTrack} playAll={playAll} favs={favs} onToggleFav={onToggleFav} />
              {moreBtn("tracks", results.tracks.items.length, results.tracks.total)}
            </>
          )}
        </div>
      )}
    </div>
  );
}
