import { useEffect, useState } from "react";
import { api, fmtTime, type AlarmsInfo, type AudioDevice, type PlayerState, type RecordStatus } from "../api";
import { Icon } from "../Icon";
import { t } from "../i18n";
import { fmtFormat, liveOverride, nextRepeatMode } from "../player";

export function PlayerBar({ state, devices, act, say, alarms, refreshDevices, npOpen, onToggleNp, onToggleDisplay, onOpenSignalPath }: { state: PlayerState | null; devices: AudioDevice[]; act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>; say: (m: string) => void; alarms: AlarmsInfo | null; refreshDevices: () => Promise<void>; npOpen: boolean; onToggleNp: () => void; onToggleDisplay: () => void; onOpenSignalPath: () => void }) {
  const playing = state?.status === "playing";
  const [menuOpen, setMenuOpen] = useState(false);
  const cur = state?.current;
  const pos = state?.position_secs ?? 0;
  const dur = state?.duration_secs ?? cur?.duration_secs ?? 0;
  // flux live (webradio) : pas de durée ni de seek, badge « EN DIRECT » + titre ICY
  const live = state?.is_live ?? false;
  const sleepLeft = alarms?.sleep_remaining_secs ?? null;
  // enregistrement radio « comme à l'ancienne » (#101) : polling tant qu'on
  // est sur un flux live ou qu'un enregistrement tourne
  const [rec, setRec] = useState<RecordStatus | null>(null);
  const recording = rec?.recording ?? false;
  useEffect(() => {
    if (!live && !recording) return;
    let on = true;
    const tick = async () => {
      try { const st = await api.recordStatus(); if (on) setRec(st); } catch { /* serveur indispo */ }
    };
    tick();
    const iv = window.setInterval(tick, 2000);
    return () => { on = false; window.clearInterval(iv); };
  }, [live, recording]);
  const recUrl = live && cur && /^https?:\/\//.test(cur.uri) ? cur.uri : null;
  return (
    <footer className="player">
      <div className="now">
        {cur ? (<><div className={`cover ${npOpen ? "active" : ""}`} title={npOpen ? "Fermer le panneau lecture en cours" : "Pochette / Infos / Paroles de la lecture en cours"} onClick={onToggleNp}>{cur.has_cover ? <img src={api.coverUrl(cur.id)} alt="" /> : <Icon name={live ? "radio" : "note"} size={22} />}</div>
          <div className="meta"><div className="title">{cur.title}</div><div className="artist">{liveOverride(live, state?.stream_title, cur.artist)}</div></div></>) : <div className="meta"><div className="title">Aucune lecture</div></div>}
      </div>
      <div className="center">
        <div className="controls">
          <button className={state?.shuffle ? "active" : ""} title="Aléatoire" onClick={() => act(() => api.shuffle(!state?.shuffle))}><Icon name="shuffle" size={20} /></button>
          <button title="Précédent" onClick={() => act(() => api.prev())}><Icon name="prev" size={22} /></button>
          <button className="play" title={playing ? "Pause" : "Lecture"} onClick={() => act(() => (playing ? api.pause() : api.resume()))}>{playing ? <Icon name="pause" size={18} /> : <Icon name="play" size={18} />}</button>
          <button title="Stop" onClick={() => act(() => api.stop())}><Icon name="stop" size={18} /></button>
          <button title="Suivant" onClick={() => act(() => api.next())}><Icon name="next" size={22} /></button>
          <button className={state?.repeat !== "off" ? "active" : ""} title="Répéter" onClick={() => act(() => api.repeat(nextRepeatMode(state?.repeat ?? "off")))}><Icon name="repeat" size={20} /></button>
        </div>
        <div className="seek">
          {live ? (
            <>
              <span className="badge live">{t("EN DIRECT")}</span>
              <span className="num-time" title="Temps écoulé depuis le début du flux">{fmtTime(pos)}</span>
            </>
          ) : (
            <>
              <span>{fmtTime(pos)}</span>
              <input type="range" min={0} max={dur || 0} step={0.1} value={Math.min(pos, dur || 0)} aria-label="Progression"
                onChange={(e) => act(() => api.seek(Number(e.target.value)))} />
              <span>{fmtTime(dur)}</span>
            </>
          )}
        </div>
      </div>
      <div className="right">
        {state?.output_mode === "browser" && <span className="badge" title="Le son sort dans ce navigateur"><Icon name="speaker" size={12} /> Navigateur</span>}
        {sleepLeft != null && <span className="badge" title={`Minuterie de sommeil : pause automatique dans ${fmtTime(sleepLeft)}`}>
          <Icon name="moon" size={12} /> {fmtTime(sleepLeft)}
        </span>}
        {alarms?.wake_time && <span className="badge" title={`Réveil programmé à ${alarms.wake_time} (heure locale)`}>
          <Icon name="alarm" size={12} /> {alarms.wake_time}
        </span>}
        {recUrl && (recording ? (
          <button className="badge badge-btn rec-active" title={t("Arrêter l'enregistrement")} onClick={async () => {
            try {
              const st = await api.recordStop();
              setRec(st);
              say(st.files.length > 0
                ? `${t("Enregistrement arrêté")} — ${st.files.length} ${t("fichier(s)")} · ${st.output_dir ?? ""}`
                : t("Enregistrement arrêté"));
            } catch (e) { say(e instanceof Error ? e.message : String(e)); }
          }}>
            <span className="rec-dot" /> {fmtTime(rec?.elapsed_secs ?? 0)}
          </button>
        ) : (
          <button className="icon-btn-out" title={t("Enregistrer la radio en cours (découpe auto par morceau)")} onClick={async () => {
            try {
              const st = await api.recordStart(recUrl);
              setRec(st);
              say(t("Enregistrement démarré"));
            } catch (e) { say(e instanceof Error ? e.message : String(e)); }
          }}>
            <Icon name="record" size={18} />
          </button>
        ))}
        {cur && <button className="icon-btn-out" title="Partager un lien public de la piste en cours" onClick={async () => {
          try {
            const sh = await api.createShare("track", cur.id);
            const url = api.shareUrl(sh.token);
            await navigator.clipboard?.writeText(url).catch(() => {});
            say(`Lien de partage copié : ${url}`);
          } catch (e) { say(e instanceof Error ? e.message : String(e)); }
        }}><Icon name="share" size={20} /></button>}
        <button className="icon-btn-out" title="Mode affichage plein écran « de loin » (écran HDMI — #display)" onClick={onToggleDisplay}>
          <Icon name="display" size={20} />
        </button>
        <button className={`icon-btn-out ${state?.output_mode === "browser" ? "active" : ""}`} title="Choisir la sortie (Jouer ici, Caster…)" onClick={() => { setMenuOpen((v) => !v); refreshDevices(); }}>
          <Icon name="cast" size={20} />
        </button>
        {menuOpen && (
          <>
            <div className="menu-overlay" onClick={() => setMenuOpen(false)} />
            <div className="output-menu">
              <div className="out-title">Lire sur…</div>
              <div className="out-grid">
                <button className={`out-tile ${state?.output_mode === "browser" ? "active" : ""}`}
                  onClick={() => { act(() => api.setOutput(state?.output_mode === "browser" ? "local" : "browser"), state?.output_mode === "browser" ? "Sortie : DAC local" : "Lecture dans ce navigateur"); setMenuOpen(false); }}>
                  <Icon name="speaker" size={30} />
                  <span>{state?.output_mode === "browser" ? "Ce navigateur ✓" : "Jouer ici"}</span>
                </button>
                <button className="out-tile" onClick={() => { say("Regroupement multiroom — prévu en v0.6"); setMenuOpen(false); }}>
                  <Icon name="group" size={30} />
                  <span>Regroupement</span>
                </button>
                <button className="out-tile" onClick={() => { say("Caster (AirPlay/Chromecast) — prévu en v0.6"); setMenuOpen(false); }}>
                  <Icon name="cast" size={30} />
                  <span>Caster</span>
                </button>
                <button className="out-tile" onClick={() => { say("Contrôler d'autres dispositifs — prévu en v0.6"); setMenuOpen(false); }}>
                  <Icon name="devices" size={30} />
                  <span>Autres dispositifs</span>
                </button>
              </div>
            </div>
          </>
        )}
        {cur && <button className="badge badge-btn" title={t("Signal path — chaîne de traitement appliquée au flux en cours (#77)")} onClick={onOpenSignalPath}>
          <Icon name="sliders" size={12} /> {t("Signal path")}
        </button>}
        {state?.current_format && <span className="badge hide-sm">{fmtFormat(state.current_format)}</span>}
        {state?.output_backend && <span className="badge hide-sm" title="Backend de sortie audio actuellement utilisé">{state.output_backend}</span>}
        <select value={state?.audio_device ?? ""} onChange={(e) => act(() => api.selectDevice(e.target.value || null))} aria-label="Périphérique audio"
          title={devices.length === 0 ? "Aucun périphérique de sortie détecté — si vous lancez le binaire Linux/WSL, les DAC USB Windows n'y sont pas visibles : lancez auris.exe sous Windows" : "Périphérique audio"}>
          <option value="">DAC par défaut</option>
          {devices.length === 0 && <option value="" disabled>Aucun périphérique détecté</option>}
          {devices.map((d) => <option key={d.name} value={d.name}>{d.name}{d.is_default ? " ★" : ""}{d.supports_i24 ? " (DoP)" : ""}</option>)}
        </select>
        <button className="icon-btn" title="Rechercher à nouveau les périphériques audio (DAC branché à chaud)" onClick={() => refreshDevices()}><Icon name="refresh" size={16} /></button>
        {state?.volume_mode === "disabled"
          ? <span className="badge hide-sm" title="Volume géré par le DAC/ampli (bit-perfect)">bit-perfect · vol. sur l'ampli</span>
          : (<>
            <input type="range" min={0} max={state?.max_volume ?? 100} value={state?.muted ? 0 : state?.volume ?? 100} aria-label="Volume"
              onChange={(e) => act(() => api.volume(Number(e.target.value)))} />
            <span className="vol">{state?.muted ? 0 : state?.volume ?? 100}</span>
          </>)}
      </div>
    </footer>
  );
}

/// Panneau latéral « lecture en cours » (style Volumio) : onglets Pochette / Infos / Paroles.
/// Paroles synchronisées (LRC) avec ligne active suivie pendant la lecture.
