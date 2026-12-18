import { Icon } from "../Icon";
import { api, fmtTime, type PlayerState, type SignalPath } from "../api";
import { t } from "../i18n";
import { fmtFormat, fmtPcmKbps, liveOverride, trackCover } from "../player";
import { SmartImg } from "../components/SmartImg";
import { useCallback, useEffect, useRef, useState } from "react";

/// Mode affichage plein écran « de loin » pour écran HDMI (#42) :
/// pochette XXL + horloge + contrôles tactiles, curseur masqué après 3 s d'inactivité.
export function DisplayView({ state, act, onExit }: { state: PlayerState | null; act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>; onExit: () => void }) {
  const [now, setNow] = useState(new Date());
  const [cursorOn, setCursorOn] = useState(true);
  const [moreOpen, setMoreOpen] = useState(false);
  const hideTimer = useRef<number | null>(null);
  const poke = useCallback(() => {
    setCursorOn(true);
    if (hideTimer.current) window.clearTimeout(hideTimer.current);
    hideTimer.current = window.setTimeout(() => setCursorOn(false), 3000);
  }, []);
  useEffect(() => {
    const id = window.setInterval(() => setNow(new Date()), 1000);
    poke();
    return () => { window.clearInterval(id); if (hideTimer.current) window.clearTimeout(hideTimer.current); };
  }, [poke]);

  const cur = state?.current;
  const playing = state?.status === "playing";
  const live = state?.is_live ?? false;
  const pos = state?.position_secs ?? 0;
  const dur = state?.duration_secs ?? cur?.duration_secs ?? 0;
  const vol = state?.volume ?? 0;
  const cover = cur ? trackCover(cur) : null;

  return (
    <div className={`display${cursorOn ? "" : " nocursor"}`} onMouseMove={poke} onTouchStart={poke}>
      {cover && (
        <>
          <div className="display-glow" style={{ backgroundImage: `url("${cover}")` }} aria-hidden="true" />
          <div className="display-veil" aria-hidden="true" />
        </>
      )}
      {/* #787: corner buttons, always on screen (no Escape key on a tablet) */}
      <div className="display-top">
        <button className="display-more" title={t("Options")} aria-label={t("Options")} aria-expanded={moreOpen} onClick={() => setMoreOpen((v) => !v)}><Icon name="dots" size={22} /></button>
        <button className="display-close" title={t("Quitter le mode affichage (Échap)")} aria-label={t("Quitter le mode affichage (Échap)")} onClick={onExit}><Icon name="close" size={22} /></button>
      </div>
      {moreOpen && (
        <>
          <div className="menu-overlay" onClick={() => setMoreOpen(false)} />
          <div className="more-menu">
            <button className="more-item" onClick={() => act(() => api.mute(!state?.muted))}>
              <Icon name="speaker" size={18} /> {state?.muted ? t("Réactiver le son") : t("Couper le son")}
            </button>
            <div className="more-sep" />
            <div className="more-label">{t("Volume")}</div>
            <div className="display-vol-row">
              <button className="icon-btn" title={t("Volume -")} aria-label={t("Volume -")} onClick={() => act(() => api.volume(Math.max(0, vol - 5)))}><Icon name="minus" size={20} /></button>
              <span className="display-vol">{vol}%</span>
              <button className="icon-btn" title={t("Volume +")} aria-label={t("Volume +")} onClick={() => act(() => api.volume(Math.min(100, vol + 5)))}><Icon name="plus" size={20} /></button>
            </div>
          </div>
        </>
      )}
      <div className="display-cover">
        <SmartImg local={cover} icon={live ? "radio" : "note"} size={160} />
      </div>
      <div className="display-info">
        <div className="display-clock">{now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</div>
        <div className="display-date">{now.toLocaleDateString([], { weekday: "long", day: "numeric", month: "long" })}</div>
        <div className="display-title">{cur ? cur.title : t("Aucune lecture")}</div>
        {cur && <div className="display-artist">{liveOverride(live, state?.stream_title, cur.artist)}</div>}
        {cur?.album && <div className="display-album">{cur.album}</div>}
        {live ? (
          <div className="display-live"><span className="badge live">{t("EN DIRECT")}</span><span className="num-time">{fmtTime(pos)}</span></div>
        ) : (
          dur > 0 && (
            <div className="display-seek">
              <span>{fmtTime(pos)}</span>
              <input type="range" min={0} max={dur} step={0.1} value={Math.min(pos, dur)} aria-label="Progression"
                onChange={(e) => act(() => api.seek(Number(e.target.value)))} />
              <span>{fmtTime(dur)}</span>
            </div>
          )
        )}
        <div className="display-controls">
          <button title={t("Précédent")} onClick={() => act(() => api.prev())}><Icon name="prev" size={28} /></button>
          <button className="big" title={playing ? t("Pause") : t("Lecture")} onClick={() => act(() => (playing ? api.pause() : api.resume()))}>
            {playing ? <Icon name="pause" size={34} /> : <Icon name="play" size={34} />}
          </button>
          <button title={t("Suivant")} onClick={() => act(() => api.next())}><Icon name="next" size={28} /></button>
        </div>
      </div>
    </div>
  );
}

/// DSD stage detail per playback mode (#794).
export function dsdDetail(mode: "dop" | "pcm" | "native", backend: string): string {
  if (mode === "native") {
    return backend === "dsd-natif" ? t("DSD natif (DSD_U32_BE) vers le DAC, sans DoP") : t("DSD natif indisponible — repli DoP");
  }
  return mode === "dop" ? "DSD over PCM (DoP) vers le DAC" : "DSD converti en PCM haute fréquence";
}

/// The native DSD path opens the DAC directly even when `exclusive` is false (#794).
export function isDirectOutput(sp: { exclusive: boolean; output_backend: string }): boolean {
  return sp.exclusive || sp.output_backend === "dsd-natif";
}

/// Exclusivity stage label: ALSA direct on the native DSD path (Linux), WASAPI otherwise (#794).
export function exclusiveLabel(backend: string): string {
  return backend === "dsd-natif" ? t("ALSA direct") : t("WASAPI exclusif");
}

/// Modale « Signal path » façon Roon (#77) : la chaîne de traitement appliquée
/// au flux en cours (source → format → bit-perfect → DSD → loudness → EQ →
/// volume → sortie), rafraîchie en direct.
export function SignalPathModal({ onClose, onOpenSettings }: { onClose: () => void; onOpenSettings: () => void }) {
  const [sp, setSp] = useState<SignalPath | null>(null);
  useEffect(() => {
    let dead = false;
    const load = async () => { try { const d = await api.signalPath(); if (!dead) setSp(d); } catch { /* ignore */ } };
    load();
    const iv = setInterval(load, 2000);
    return () => { dead = true; clearInterval(iv); };
  }, []);
  const fmt = sp && sp.format_kind
    ? { kind: sp.format_kind, sample_rate: sp.sample_rate ?? undefined, bits: sp.bits ?? undefined, channels: sp.channels ?? undefined }
    : null;
  const stages: { label: string; detail: string; on: boolean }[] = !sp ? [] : [
    { label: t("Source"), detail: sp.live ? `Radio web — ${sp.uri}` : sp.uri, on: true },
    { label: t("Format natif"), detail: fmt ? [fmtFormat(fmt), fmtPcmKbps(fmt)].filter(Boolean).join(" · ") : "—", on: fmt != null },
    { label: t("Bit-perfect"), detail: sp.resampling ? t("Rééchantillonnage autorisé vers la cadence de la sortie") : t("Aucun rééchantillonnage — flux bit-perfect"), on: !sp.resampling },
    ...(sp.format_kind === "dsd" ? [{ label: "DSD", detail: dsdDetail(sp.dsd_mode, sp.output_backend), on: true }] : []),
    ...(sp.output_mode === "local" ? [{ label: exclusiveLabel(sp.output_backend), detail: isDirectOutput(sp) ? t("Actif — le flux prend le DAC en exclusif") : t("Inactif — mode partagé"), on: isDirectOutput(sp) }] : []),
    { label: "DSP", detail: sp.dsp.startsWith("CamillaDSP") ? `Délégué à ${sp.dsp} — convolution / correction de pièce externe` : "Interne — EQ paramétrique + loudness R128", on: sp.dsp.startsWith("CamillaDSP") },
    { label: "Loudness R128", detail: sp.loudness && !sp.dsp.startsWith("CamillaDSP") ? `Cible ${sp.loudness_target_lufs} LUFS${sp.loudness_gain_db != null ? ` · gain ${sp.loudness_gain_db.toFixed(1)} dB sur ce morceau` : ""}` : t("Désactivée"), on: sp.loudness && !sp.dsp.startsWith("CamillaDSP") },
    { label: t("Égaliseur"), detail: sp.eq_enabled && sp.eq_bands.length > 0 ? sp.eq_bands.map((b) => `${b.freq_hz} Hz ${b.gain_db > 0 ? "+" : ""}${b.gain_db} dB`).join(", ") : t("Plat / désactivé"), on: sp.eq_enabled && sp.eq_bands.length > 0 },
    { label: t("Enchaînements"), detail: [sp.gapless ? "gapless" : null, sp.crossfade_secs > 0 ? `crossfade ${sp.crossfade_secs} s` : null].filter(Boolean).join(" · ") || t("direct"), on: sp.gapless || sp.crossfade_secs > 0 },
    { label: t("Volume"), detail: sp.volume_mode === "disabled" ? t("Bit-perfect — volume réglé sur l'ampli") : `${t("logiciel")} · ${sp.volume_curve === "logarithmic" ? t("courbe logarithmique") : t("courbe linéaire")} · ${sp.muted ? t("muet") : `${sp.volume}/${sp.max_volume}`}`, on: sp.volume_mode === "software" && !sp.muted },
    { label: t("Sortie"), detail: `${sp.device || t("DAC par défaut")} · ${sp.output_backend}${sp.output_mode === "browser" ? " · navigateur" : sp.output_mode === "cast" ? " · Chromecast" : ""}`, on: true },
  ];
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal wide" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2><Icon name="sliders" size={20} /> {t("Signal path")}</h2>
          <button className="icon-btn" title={t("Fermer")} onClick={onClose}><Icon name="close" size={18} /></button>
        </div>
        {sp ? (
          <>
            <div className="sp-track" title={sp.uri}>{sp.live ? t("EN DIRECT") : sp.title}{sp.stream_title ? ` — ${sp.stream_title}` : ""}</div>
            <div className="sp-stages">
              {stages.map((s) => (
                <div key={s.label} className={`sp-stage ${s.on ? "on" : ""}`}>
                  <span className="sp-dot" />
                  <span className="sp-label">{s.label}</span>
                  <span className="sp-detail" title={s.detail}>{s.detail}</span>
                </div>
              ))}
            </div>
            <div className="modal-foot">
              <button className="btn primary" onClick={onOpenSettings}>{t("Réglages de lecture")}</button>
            </div>
          </>
        ) : <div className="empty">{t("Chargement…")}</div>}
      </div>
    </div>
  );
}

