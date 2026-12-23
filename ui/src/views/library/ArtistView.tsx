import { Icon } from "../../Icon";
import { api, fmtTime, type ArtistDetail, type ArtistInfo, type Track } from "../../api";
import { BrowseBtn, FavHeart } from "../../components/FavHeart";
import { SmartImg } from "../../components/SmartImg";
import { TrackTable } from "../../components/TrackTable";
import { t } from "../../i18n";
import { type NowPlaying } from "../../nowPlaying";
import { cl } from "../../text";
import { type LibProps } from "../types";
import { useEffect, useState } from "react";

export function ArtistView({ id, name, current, playAll, favs, onToggleFav, onBack, onOpenAlbum, onBrowseAlbum }: { id: string; name: string; current?: NowPlaying | null; playAll: (t: Track[]) => void; onBack: () => void; onOpenAlbum: (a: { id: string; title: string; artist: string }) => void; onBrowseAlbum: (id: string) => void } & LibProps) {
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
                  <FavHeart on={favs.albums.includes(a.id)} onToggle={() => onToggleFav("album", a.id)} />
                  <BrowseBtn onClick={() => onBrowseAlbum(a.id)} />
                </div>
                <div className="t">{a.title}</div>
                <div className="s">{a.artist}{a.year ? <> · <a className="year-link" title={t("Ouvrir dans Parcourir")} onClick={(e) => { e.stopPropagation(); onBrowseAlbum(a.id); }}>{a.year}</a></> : ""} · {cl(a.track_count, "titre", "titres")}</div>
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
      <TrackTable tracks={tracks} current={current} playAll={playAll} favs={favs} onToggleFav={onToggleFav} />
    </div>
  );
}
