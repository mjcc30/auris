import { Icon } from "../../Icon";
import { api, type Album, type Track } from "../../api";
import { FavHeart } from "../../components/FavHeart";
import { TrackTable } from "../../components/TrackTable";
import { t } from "../../i18n";
import { playingProps, playingRow, type NowPlaying } from "../../nowPlaying";
import { type LibProps } from "../types";
import { useCallback, useEffect, useState } from "react";

export function AlbumView({ id, title, artist, current, playAll, playTrack, say, favs, onToggleFav, onBack, onBrowseAlbum }: { id: string; title: string; artist: string; current?: NowPlaying | null; playAll: (t: Track[]) => void; playTrack: (t: Track) => void; say: (m: string) => void; onBack: () => void; onBrowseAlbum: (id: string) => void } & LibProps) {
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
  const credits = tracks.filter((tr) => tr.composer || tr.producer || tr.isrc);
  const playingCredit = playingRow(credits.map((tr) => tr.uri), current);
  return (
    <div>
      <div className="toolbar">
        <button className="btn ghost sm" onClick={onBack}><Icon name="back" size={16} /> Retour</button>
        <button className="btn sm" onClick={() => tracks.length && playAll(tracks)}><Icon name="play" size={14} filled /> Tout lire</button>
        <button className="btn ghost sm" title={t("Ouvrir le dossier de l'album dans Parcourir")}
          onClick={() => onBrowseAlbum(id)}>
          <Icon name="folder" size={16} /> {t("Parcourir")}
        </button>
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
      <h1>{title} <FavHeart on={favs.albums.includes(id)} onToggle={() => onToggleFav("album", id)} /></h1>
      <h2 style={{ marginTop: 0 }}>{artist}</h2>
      {album && [album.year, album.label, album.publisher, album.copyright].some((v) => v != null && v !== "") && (
        <div className="s" style={{ marginTop: -10, marginBottom: 10 }}>
          {album.year != null
            ? <a className="year-link" title={t("Ouvrir dans Parcourir")} onClick={() => onBrowseAlbum(id)}>{album.year}</a>
            : null}
          {[album.label, album.publisher, album.copyright].filter((v) => v != null && v !== "").map((v, i) => (
            <span key={i}>{(album.year != null || i > 0) ? " · " : ""}{v}</span>
          ))}
        </div>
      )}
      {err
        ? (<div className="empty">
            <p>{t("Impossible de charger l'album : {e}", { e: err })}</p>
            <button className="btn" onClick={load}><Icon name="refresh" size={16} /> {t("Réessayer")}</button>
          </div>)
        : <TrackTable tracks={tracks} current={current} playAll={playAll} favs={favs} onToggleFav={onToggleFav} albumCover={cover ?? api.albumImageUrl(id)} />}
      {credits.length > 0 && (
        <>
          <h2>{t("Crédits")}</h2>
          <table className="tracks">
            <thead><tr><th>#</th><th>{t("Titre")}</th><th>{t("Compositeur")}</th><th>{t("Producteur")}</th><th>ISRC</th></tr></thead>
            <tbody>
              {credits.map((t, i) => (
                <tr key={t.id} {...playingProps(i === playingCredit, "link")} onClick={() => playTrack(t)}>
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
