import { useEffect, useRef, useState } from "react";
import { api, fmtTime, type InfosResponse, type LyricsResponse, type ResolvedSource, type Source, type StreamTrack, type Track } from "../api";
import { Icon } from "../Icon";
import { SmartImg } from "./SmartImg";
import { Switch } from "./Switch";
import { t } from "../i18n";
import { fmtFormat, fmtPcmKbps, trackCover } from "../player";
import { resolvedCopyLabel, copyIconName, copyPageUrl, isDeezerExcerpt } from "../sources";
import type { NpTab } from "../views/types";

/** Under the lyrics: why there is no text, then where the answer came from. */
export function LyricsTail({ lyrics, isLive }: { lyrics: LyricsResponse; isLive: boolean }) {
  // the service failed or refused: nothing is known, so no source to name (#847)
  const down = lyrics.source === "unavailable";
  return (<>
    {lyrics.synced.length === 0 && !lyrics.plain && (
      <div className="np-muted">{down ? t("Paroles indisponibles pour le moment.") : isLive ? t("Paroles introuvables pour ce titre.") : t("Aucune parole trouvée pour cette piste.")}</div>
    )}
    {!down && <div className="np-muted np-src">source : {lyrics.source === "tag" ? "tag embarqué" : lyrics.source === "lrclib" ? "lrclib.net" : "aucune"}</div>}
  </>);
}

export function NowPlayingPanel({ track, pos, tab, setTab, onClose, isLive = false, streamTitle = null, streamTrack = null, karaoke = false, karaokeIntensity = 70, onKaraoke, onKaraokeIntensity, resolved = null, onSearch, durationSecs, initialSources = [] }: {
  track: Track; pos: number; tab: NpTab; setTab: (t: NpTab) => void; onClose: () => void;
  /** Flux live (webradio/podcast) : pas de paroles ni de fiche piste (#90). */
  isLive?: boolean; streamTitle?: string | null;
  /** Artist / title of the track the stream announces (#672). */
  streamTrack?: StreamTrack | null;
  /** Mode karaoké « Sing » (#119) : atténue la voix lead en DSP local. */
  karaoke?: boolean; karaokeIntensity?: number;
  onKaraoke?: (v: boolean) => void; onKaraokeIntensity?: (v: number) => void;
  /** Copie réellement jouée d'un titre Spotify (#833) ou Deezer (#1217) — bloc « Source ». */
  resolved?: ResolvedSource | null;
  /** "Search in Auris": opens Search with "artist title" (#672). */
  onSearch?: (q: string) => void;
  /** Length of what is played (`duration_secs` of the state), in seconds (#1217). */
  durationSecs?: number;
  /** Test: sources known at the first render. */
  initialSources?: Source[];
}) {
  const icy = isLive ? streamTrack : null;
  const icyArtist = icy?.artist ?? null;
  const icyTitle = icy?.title ?? null;
  const [lyrics, setLyrics] = useState<LyricsResponse | null>(null);
  const [lyricsErr, setLyricsErr] = useState<string | null>(null);
  const [infos, setInfos] = useState<InfosResponse | null>(null);
  const [infosErr, setInfosErr] = useState<string | null>(null);
  const [sources, setSources] = useState<Source[]>(initialSources);
  useEffect(() => { api.sources().then(setSources).catch(() => {}); }, []);
  const source = sources.find((s) => s.id === track.source_id);
  const sourceName = source?.name;
  const service = source?.kind === "deezer" ? "Deezer" : "Spotify";
  const excerpt = isDeezerExcerpt(source?.kind, resolved != null, durationSecs, track.duration_secs);
  // #870 : page web de la copie réellement jouée (YouTube watch, item
  // archive.org, titre Qobuz/Tidal) — le kind vient de la liste des sources.
  const resolvedKind = resolved ? sources.find((s) => s.id === resolved.source_id)?.kind : undefined;
  const copyUrl = resolved ? copyPageUrl(resolved.uri, resolvedKind) : null;
  const cover = trackCover(track);
  const activeRef = useRef<HTMLDivElement | null>(null);
  // #214 : vue plein écran « zen » de la pochette (double-clic sur la cover)
  const [zen, setZen] = useState(false);
  const zenRef = useRef<HTMLDivElement | null>(null);
  const coverRef = useRef<HTMLDivElement | null>(null);
  const wasZen = useRef(false);
  useEffect(() => {
    if (zen) {
      wasZen.current = true;
      zenRef.current?.focus();
      const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") setZen(false); };
      window.addEventListener("keydown", onKey);
      return () => window.removeEventListener("keydown", onKey);
    }
    if (wasZen.current) { wasZen.current = false; coverRef.current?.focus(); }
  }, [zen]);
  // Recharge les paroles + infos à chaque changement de piste (pas pour un flux live).
  // #833 : erreurs séparées — l'échec des paroles ne pollue plus l'onglet Infos.
  useEffect(() => {
    setLyrics(null);
    setLyricsErr(null);
    setInfos(null);
    setInfosErr(null);
    if (isLive) {
      // #672: lyrics of the current ICY artist/title, while it is known.
      if (!icyArtist || !icyTitle) return;
      let live = true;
      api.lyricsLookup(icyArtist, icyTitle)
        .then((l) => { if (live) setLyrics(l); })
        .catch((e) => { if (live) setLyricsErr(e instanceof Error ? e.message : String(e)); });
      return () => { live = false; };
    }
    let dead = false;
    api.lyrics(track.id)
      .then((l) => { if (!dead) setLyrics(l); })
      .catch((e) => { if (!dead) setLyricsErr(e instanceof Error ? e.message : String(e)); });
    api.infos(track.id)
      .then((i) => { if (!dead) setInfos(i); })
      .catch((e) => { if (!dead) setInfosErr(e instanceof Error ? e.message : String(e)); });
    return () => { dead = true; };
  }, [track.id, isLive, icyArtist, icyTitle]);

  // A live stream has the Lyrics tab only while an ICY title is known (#672).
  const liveLyrics = isLive && icy != null;
  useEffect(() => {
    if (isLive && !liveLyrics && tab === "lyrics") setTab("cover");
  }, [isLive, liveLyrics, tab, setTab]);

  const synced = lyrics?.synced ?? [];
  // Dernière ligne dont le timestamp est <= la position courante.
  // On a live stream `pos` counts from the connection, not from the start of the
  // track (#672): no active line rather than a wrong one.
  let activeIdx = -1;
  for (let i = 0; i < synced.length && !isLive; i++) {
    if (synced[i][0] <= pos + 0.05) activeIdx = i;
    else break;
  }
  useEffect(() => {
    activeRef.current?.scrollIntoView({ block: "center" });
  }, [activeIdx]);

  const tabs: [NpTab, string][] = isLive
    ? [["cover", t("Radio")], ["infos", t("Infos")], ...(liveLyrics ? [["lyrics", t("Paroles")] as [NpTab, string]] : [])]
    : [["cover", "Pochette"], ["infos", "Infos"], ["lyrics", "Paroles"]];
  // #833 : bloc « Source » indépendant des infos — rendu même sans infos,
  // avec la copie résolue d'un titre Spotify ou Deezer quand elle est connue.
  const sourceBlock = !isLive && (sourceName || track.external_url || resolved) ? (
    <>
      <div className="np-h">{t("Source")}</div>
      <p className="np-text">
        {resolved ? resolvedCopyLabel(resolved, service) : excerpt ? t("{service}, extrait de 30 s", { service }) : sourceName}
        {(resolved || sourceName) && track.external_url ? " · " : ""}
        {track.external_url && <a href={track.external_url} target="_blank" rel="noreferrer">{t("Ouvrir sur le site de la source")}</a>}
      </p>
      {copyUrl && (
        <p className="np-text" style={{ wordBreak: "break-all" }}>
          <a href={copyUrl} target="_blank" rel="noreferrer" title={t("Ouvrir la copie dans un onglet")}>
            <Icon name={copyIconName(resolvedKind)} size={14} /> {copyUrl}
          </a>
        </p>
      )}
    </>
  ) : null;
  return (
    <>
    {/* #440 : à <880px le panneau devient une bottom sheet pleine largeur */}
    <div className="np-backdrop" onClick={onClose} aria-hidden="true" />
    <aside className="np-panel">
      <button type="button" className="np-handle" onClick={onClose} title={t("Fermer le panneau")} aria-label={t("Fermer le panneau")}><span /></button>
      <div className="np-tabs">
        {tabs.map(([t, label]) => (
          <button key={t} className={`np-tab ${tab === t ? "active" : ""}`} onClick={() => setTab(t)}>{label}</button>
        ))}
        <button className="np-close" title="Fermer" onClick={onClose}><Icon name="close" size={18} /></button>
      </div>
      <div className="np-body">
        {tab === "cover" && (
          <div className="np-cover-wrap">
            <div ref={coverRef} className={`np-cover ${isLive ? "radio" : ""}${!isLive && !cover ? " nocover" : ""}`}
              role="button" tabIndex={0} title={t("Agrandir la pochette (double-clic)")} aria-label={t("Agrandir la pochette (double-clic)")}
              onDoubleClick={() => setZen(true)}
              onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); setZen(true); } }}>
              {isLive
                ? <Icon name="radio" size={72} />
                : <SmartImg local={cover} icon="note" size={72} />}
            </div>
            <div className="np-title">{track.title}</div>
            <div className="np-artist">{isLive ? t("Radio web") : track.artist}</div>
            <div className="np-album">{isLive ? track.uri : track.album}</div>
            {icy && (
              <div className="np-icy" data-testid="np-icy">
                <div className="np-h">{t("En cours de lecture")}</div>
                <div className="np-icy-title">{icy.title}</div>
                <div className="np-icy-artist">{icy.artist}</div>
                {onSearch && (
                  <button type="button" className="btn" onClick={() => onSearch(`${icy.artist} ${icy.title}`)}>
                    <Icon name="search" size={14} /> {t("Rechercher dans Auris")}
                  </button>
                )}
              </div>
            )}
            <div className="np-badges">
              {isLive && <span className="pill live">{t("EN DIRECT")}</span>}
              {isLive && streamTitle && !icy && <span className="badge">{streamTitle}</span>}
              {track.format && <span className="badge">{fmtFormat(track.format)}</span>}
              {track.ai_flag === true && <span className="badge ai" title={t("Piste générée par IA (détection heuristique sur le titre)")}>IA</span>}
              {!isLive && track.year != null && <span className="badge">{track.year}</span>}
              {!isLive && track.genre && <span className="badge">{track.genre}</span>}
            </div>
          </div>
        )}
        {tab === "infos" && (
          <div className="np-infos">
            {onKaraoke && (
              <>
                <div className="np-h" style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                  <span>{t("Karaoké « Sing »")}</span>
                  <Switch checked={karaoke} label="karaoké" onChange={onKaraoke} />
                </div>
                {karaoke && onKaraokeIntensity && (
                  <div className="range-ctrl" style={{ margin: "6px 0 10px" }}>
                    <input type="range" min={0} max={100} value={karaokeIntensity} aria-label={t("Intensité karaoké")}
                      onChange={(e) => onKaraokeIntensity(Number(e.target.value))} />
                    <span className="vol">{karaokeIntensity}%</span>
                  </div>
                )}
                <p className="np-muted" style={{ marginTop: karaoke ? 0 : 6 }}>
                  {t("Voix lead atténuée en DSP local — OFF = bit-perfect, aucun resampling")}
                </p>
              </>
            )}
            {isLive && (
              <>
                <div className="np-h">{t("Radio web")}</div>
                <p className="np-text">{track.title}</p>
                <div className="np-h">{t("Flux")}</div>
                <p className="np-text" style={{ wordBreak: "break-all" }}>{track.uri}</p>
                <div className="np-h">{t("En cours de lecture")}</div>
                <p className="np-text">{streamTitle ?? t("—")}</p>
                <div className="np-badges" style={{ justifyContent: "flex-start", marginTop: 10 }}>
                  <span className="pill live">{t("EN DIRECT")}</span>
                  {track.format && <span className="badge">{fmtFormat(track.format)}</span>}
                  {track.ai_flag === true && <span className="badge ai" title={t("Piste générée par IA (détection heuristique sur le titre)")}>IA</span>}
                </div>
              </>
            )}
            {!isLive && !infos && !infosErr && <div className="np-muted">Chargement…</div>}
            {!isLive && infosErr && <div className="np-muted">{t("Infos indisponibles pour cette piste.")}</div>}
            {infos && !isLive && (<>
              {infos.bio && (<>
                <div className="np-h">{infos.album_artist}</div>
                <p className="np-text">{infos.bio}</p>
              </>)}
              {infos.album_info && (<>
                <div className="np-h">L'album</div>
                <p className="np-text">
                  {infos.album_info.title} — {infos.album_info.artist}
                  {infos.album_info.year != null ? `, ${infos.album_info.year}` : ""}
                  {` · ${infos.album_info.track_count} pistes · ${fmtTime(infos.album_info.duration_secs)}`}
                </p>
              </>)}
              <div className="np-h">Cette piste</div>
              <p className="np-text">
                {track.title}
                {track.track_number != null ? ` · piste ${track.track_number}${track.disc_number != null ? ` (disque ${track.disc_number})` : ""}` : ""}
                {track.duration_secs != null ? ` · ${fmtTime(track.duration_secs)}` : ""}
                {track.format ? ` · ${fmtFormat(track.format)}` : ""}
              </p>
              {sourceBlock}
              {(() => {
                const rows: [string, string | null][] = [
                  [t("Débit effectif"), fmtPcmKbps(track.format)],
                  [t("BPM"), infos.bpm != null ? `${Math.round(infos.bpm)} BPM` : null],
                  [t("Compositeur"), infos.composer],
                  [t("Producteur"), infos.producer],
                  [t("Label"), infos.label ?? infos.album_info?.label ?? null],
                  [t("Éditeur"), infos.publisher ?? infos.album_info?.publisher ?? null],
                  ["ISRC", infos.isrc],
                  ["Copyright", infos.copyright ?? infos.album_info?.copyright ?? null],
                ].filter((r): r is [string, string | null] => !!r[1]);
                if (!rows.length) return null;
                return (<>
                  <div className="np-h">{t("Crédits")}</div>
                  <table className="np-credits"><tbody>
                    {rows.map(([k, v]) => <tr key={k}><td>{k}</td><td>{v}</td></tr>)}
                  </tbody></table>
                </>);
              })()}
              {infos.comment && (<>
                <div className="np-h">Commentaire</div>
                <p className="np-text">{infos.comment}</p>
              </>)}
              {(() => {
                const mb = infos.musicbrainz;
                const utile = mb && (mb.mbid || mb.release || mb.label || mb.rating != null || (mb.tags?.length ?? 0) > 0 || (mb.isrcs?.length ?? 0) > 0);
                if (!utile) return null;
                return (<>
                <div className="np-h">MusicBrainz</div>
                <table className="np-credits"><tbody>
                  {mb.release && <tr><td>Sortie</td><td>
                    {mb.url
                      ? <a href={mb.url} target="_blank" rel="noreferrer">{mb.release}</a>
                      : mb.release}
                    {mb.release_date ? ` (${mb.release_date})` : ""}
                  </td></tr>}
                  {mb.label && <tr><td>Label</td><td>{mb.label}</td></tr>}
                  {mb.isrcs?.length > 0 && <tr><td>ISRC</td><td>{mb.isrcs.join(", ")}</td></tr>}
                  {mb.rating != null && <tr><td>Note</td><td>{mb.rating.toFixed(1)} / 5{mb.rating_count != null ? ` (${mb.rating_count} votes)` : ""}</td></tr>}
                </tbody></table>
                {mb.tags?.length > 0 && (
                  <div className="np-badges" style={{ marginTop: 6 }}>
                    {mb.tags.slice(0, 8).map((tg) => <span key={tg} className="badge">{tg}</span>)}
                  </div>
                )}
              </>);
              })()}
            </>)}
            {!infos && sourceBlock}
          </div>
        )}
        {tab === "lyrics" && (!isLive || liveLyrics) && (
          <div className="np-lyrics">
            {!lyrics && !lyricsErr && <div className="np-muted">Chargement…</div>}
            {lyricsErr && <div className="np-muted">{lyricsErr}</div>}
            {lyrics && synced.length > 0 && synced.map(([ts, line], i) => (
              <div
                key={`${ts}-${i}`}
                ref={i === activeIdx ? activeRef : undefined}
                className={`line ${i === activeIdx ? "active" : ""}`}
              >{line}</div>
            ))}
            {lyrics && synced.length === 0 && lyrics.plain && (
              <p className="np-text">{lyrics.plain}</p>
            )}
            {lyrics && <LyricsTail lyrics={lyrics} isLive={isLive} />}
          </div>
        )}
      </div>
    </aside>
    {zen && (
      <div className="zen" role="dialog" aria-modal="true" ref={zenRef} tabIndex={-1}
        aria-label={t("Vue plein écran de la pochette — Échap ou clic pour quitter")}
        onClick={() => setZen(false)}>
        <div className="zen-cover">
          {isLive
            ? <Icon name="radio" size={96} />
            : <SmartImg local={cover} icon="note" size={96} />}
        </div>
        <div className="zen-meta">
          <div className="zen-title">{track.title}</div>
          <div className="zen-artist">{isLive ? t("Radio web") : track.artist}</div>
          <div className="zen-album">{isLive ? track.uri : track.album}</div>
        </div>
        {!isLive && (
          <div className="zen-seek">
            <input type="range" min={0} max={track.duration_secs ?? 0} value={Math.min(pos, track.duration_secs ?? 0)} aria-label={t("Progression")} readOnly disabled />
          </div>
        )}
      </div>
    )}
    </>
  );
}
