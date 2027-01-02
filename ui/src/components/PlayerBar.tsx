import { useEffect, useState } from "react";
import { api, fmtTime, type AlarmsInfo, type AudioDevice, type CastDevice, type CastStatus, type LiveClients, type PlayerState, type RecordStatus, type Source } from "../api";
import { clientId } from "../device";
import { DeviceList } from "./DeviceList";
import { Icon } from "../Icon";
import { t } from "../i18n";
import { fmtFormat, liveOverride, nextRepeatMode, trackCover } from "../player";
import { resolvedCopyLabel, sourceBadge } from "../sources";
import { SmartImg } from "./SmartImg";
import type { Say } from "./Toast";

/** Label of an output device in the player-bar selector: default star, DoP, Bluetooth (#34). */
export function deviceOptionLabel(d: AudioDevice): string {
  return `${d.name}${d.is_default ? " ★" : ""}${d.supports_i24 ? " (DoP)" : ""}${d.is_bluetooth ? " (BT)" : ""}`;
}

/** Liste des récepteurs Chromecast dans le menu « Lire sur… » (#28). Exportée pour les tests. */
export function CastDeviceList({ state, cast, onScan, onPick, onStop }: {
  state: PlayerState | null;
  cast: CastStatus | null;
  onScan: () => void;
  onPick: (d: CastDevice) => void;
  onStop: () => void;
}) {
  return (
    <>
      <div className="more-sep" />
      <div className="more-label">{t("Appareils Cast (Chromecast)")}</div>
      <button className="more-item" onClick={onScan}>
        <Icon name="refresh" size={18} /> {cast?.scanning ? t("Recherche en cours…") : t("Rechercher les appareils Cast")}
      </button>
      {!cast?.available && <div className="more-label">{t("Cast désactivé dans les réglages")}</div>}
      {cast?.devices.length === 0 && !cast?.scanning && <div className="more-label">{t("Aucun appareil Cast détecté")}</div>}
      {cast?.devices.map((d) => {
        const active = state?.output_mode === "cast" && cast.active?.device.id === d.id;
        return (
          <button key={d.id} className={`more-item${active ? " active" : ""}`} onClick={() => onPick(d)}>
            <Icon name="cast" size={18} /> {d.name}{d.model ? ` · ${d.model}` : ""}{active ? " ✓" : ""}
          </button>
        );
      })}
      {state?.output_mode === "cast" && <button className="more-item" onClick={onStop}>
        <Icon name="stop" size={18} /> {t("Arrêter le cast")}
      </button>}
    </>
  );
}

export function PlayerBar({ state, devices, act, say, alarms, refreshDevices, npOpen, onToggleNp, onToggleDisplay, onOpenSignalPath, sources, initialMenuOpen = false, initialCastOpen = false, initialMoreOpen = false }: { state: PlayerState | null; devices: AudioDevice[]; act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>; say: Say; alarms: AlarmsInfo | null; refreshDevices: () => Promise<void>; npOpen: boolean; onToggleNp: () => void; onToggleDisplay: () => void; onOpenSignalPath: () => void; /** Sources actives, pour l'icône du badge de copie résolue (#833). */ sources?: Source[]; /** test : menu « Lire sur… » ouvert au rendu initial */ initialMenuOpen?: boolean; /** test : liste Cast ouverte au rendu initial (#28) */ initialCastOpen?: boolean; /** test : menu « ⋯ » ouvert au rendu initial */ initialMoreOpen?: boolean }) {
  const playing = state?.status === "playing";
  const [menuOpen, setMenuOpen] = useState(initialMenuOpen);
  // #171 : menu « ⋯ » qui regroupe affichage / sortie / signal path / partage / périphérique
  const [moreOpen, setMoreOpen] = useState(initialMoreOpen);
  // Chromecast (CastV2) — #28 : liste des récepteurs dans le menu « Lire sur… »
  const [castOpen, setCastOpen] = useState(initialCastOpen);
  const [cast, setCast] = useState<CastStatus | null>(null);
  // #668: other devices with Auris open, and the one "Play here" targets
  const [devOpen, setDevOpen] = useState(false);
  const [clients, setClients] = useState<LiveClients | null>(null);
  const loadClients = () => api.liveClients().then(setClients).catch(() => {});
  useEffect(() => { if (menuOpen) loadClients(); }, [menuOpen]);
  const me = clientId();
  const hereActive = state?.output_mode === "browser" && (clients?.target ?? me) === me;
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
  // #833 : badge de la copie réellement jouée d'un titre Spotify, quand connue.
  const resolved = state?.resolved ?? null;
  const resolvedBadge = resolved && cur && (cur.uri.startsWith("spotify:") || sources?.find((s) => s.id === cur.source_id)?.kind === "deezer")
    ? { icon: sourceBadge(resolved.source_id, sources ?? [])?.icon ?? "link", label: resolvedCopyLabel(resolved, cur.uri.startsWith("spotify:") ? "Spotify" : "Deezer") }
    : null;
  // poll the Cast hub while the cast list is visible
  useEffect(() => {
    if (!menuOpen || !castOpen) return;
    let on = true;
    const tick = async () => {
      try { const st = await api.castDevices(); if (on) setCast(st); } catch { /* serveur indispo */ }
    };
    tick();
    const iv = window.setInterval(tick, 5000);
    return () => { on = false; window.clearInterval(iv); };
  }, [menuOpen, castOpen]);
  return (
    <footer className="player">
      <div className="now">
        {cur ? (<><div className={`cover ${npOpen ? "active" : ""}`} role="button" tabIndex={0} aria-label={npOpen ? t("Fermer le panneau lecture en cours") : t("Pochette / Infos / Paroles de la lecture en cours")} title={npOpen ? t("Fermer le panneau lecture en cours") : t("Pochette / Infos / Paroles de la lecture en cours")} onClick={onToggleNp} onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); onToggleNp(); } }}>
<SmartImg local={trackCover(cur)} icon={live ? "radio" : "note"} size={22} /></div>
          <div className="meta"><div className="title" aria-live="polite">{cur.title}</div><div className="artist">{liveOverride(live, state?.stream_title, cur.artist)}{resolvedBadge && <span className="src-badge" role="img" title={resolvedBadge.label} aria-label={resolvedBadge.label}><Icon name={resolvedBadge.icon} size={14} /></span>}</div></div></>) : <div className="meta"><div className="title">{t("Aucune lecture")}</div></div>}
      </div>
      <div className="center">
        <div className="controls">
          <button className={`ctl-shuffle${state?.shuffle ? " active" : ""}`} aria-label={t("Aléatoire")} title={t("Aléatoire")} aria-pressed={Boolean(state?.shuffle)} onClick={() => act(() => api.shuffle(!state?.shuffle))}><Icon name="shuffle" size={20} /></button>
          <button aria-label={t("Précédent")} title={t("Précédent")} onClick={() => act(() => api.prev())}><Icon name="prev" size={22} /></button>
          <button className="play" aria-label={playing ? t("Pause") : t("Lecture")} title={playing ? t("Pause") : t("Lecture")} onClick={() => act(() => (playing ? api.pause() : api.resume()))}>{playing ? <Icon name="pause" size={18} /> : <Icon name="play" size={18} />}</button>
          <button aria-label={t("Stop")} title={t("Stop")} onClick={() => act(() => api.stop())}><Icon name="stop" size={18} /></button>
          <button aria-label={t("Suivant")} title={t("Suivant")} onClick={() => act(() => api.next())}><Icon name="next" size={22} /></button>
          <button className={`ctl-repeat${state?.repeat && state.repeat !== "off" ? " active" : ""}`} aria-label={t("Répéter")} title={t("Répéter")} aria-pressed={Boolean(state?.repeat && state.repeat !== "off")} data-repeat={state?.repeat ?? "off"} onClick={() => act(() => api.repeat(nextRepeatMode(state?.repeat ?? "off")))}><Icon name={state?.repeat === "one" ? "repeatOne" : "repeat"} size={20} /></button>
        </div>
        <div className="seek">
          {live ? (
            <>
              <span className="badge live">{t("EN DIRECT")}</span>
              <span className="num-time" title={t("Temps écoulé depuis le début du flux")}>{fmtTime(pos)}</span>
            </>
          ) : (
            <>
              <span>{fmtTime(pos)}</span>
              <input type="range" min={0} max={dur || 0} step={0.1} value={Math.min(pos, dur || 0)} aria-label={t("Progression")}
                onChange={(e) => act(() => api.seek(Number(e.target.value)))} />
              <span>{fmtTime(dur)}</span>
            </>
          )}
        </div>
      </div>
      <div className="right">
        {state?.output_mode === "browser" && <span className="badge hide-sm" title={t("Le son sort dans ce navigateur")}><Icon name="speaker" size={12} /> {t("Navigateur")}</span>}
        {state?.output_mode === "cast" && <span className="badge hide-sm" title={t("Le son est casté sur {name}", { name: (state.audio_device ?? "").replace(/^cast:/, "") || t("Chromecast") })}><Icon name="cast" size={12} /> {(state.audio_device ?? "").replace(/^cast:/, "") || t("Cast")}</span>}
        {sleepLeft != null && <span className="badge hide-sm" title={t("Minuterie de sommeil : pause automatique dans {duree}", { duree: fmtTime(sleepLeft) })}>
          <Icon name="moon" size={12} /> {fmtTime(sleepLeft)}
        </span>}
        {alarms?.wake_time && <span className="badge hide-sm" title={t("Réveil programmé à {heure} (heure locale)", { heure: alarms.wake_time })}>
          <Icon name="alarm" size={12} /> {alarms.wake_time}
        </span>}
        {recUrl && (recording ? (
          <button className="badge badge-btn rec-active" aria-label={t("Arrêter l'enregistrement")} title={t("Arrêter l'enregistrement")} onClick={async () => {
            try {
              const st = await api.recordStop();
              setRec(st);
              say(st.files.length > 0
                ? `${t("Enregistrement arrêté")} — ${st.files.length} ${t("fichier(s)")} · ${st.output_dir ?? ""}`
                : t("Enregistrement arrêté"));
            } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
          }}>
            <span className="rec-dot" /> {fmtTime(rec?.elapsed_secs ?? 0)}
          </button>
        ) : (
          <button className="icon-btn-out" aria-label={t("Enregistrer la radio en cours (découpe auto par morceau)")} title={t("Enregistrer la radio en cours (découpe auto par morceau)")} onClick={async () => {
            try {
              const st = await api.recordStart(recUrl);
              setRec(st);
              say(t("Enregistrement démarré"));
            } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
          }}>
            <Icon name="record" size={18} />
          </button>
        ))}
        <button className="icon-btn-out" aria-label={t("Plus d'options (affichage, sortie, signal path, partage…)")} title={t("Plus d'options (affichage, sortie, signal path, partage…)")} onClick={() => setMoreOpen((v) => !v)}>
          <Icon name="dots" size={20} />
        </button>
        {moreOpen && (
          <>
            <div className="menu-overlay" onClick={() => setMoreOpen(false)} />
            <div className="more-menu">
              <div className="out-title">{t("Options de lecture")}</div>
              <button className="more-item" onClick={() => { setMoreOpen(false); setMenuOpen(true); refreshDevices(); }}>
                <Icon name="cast" size={18} /> {t("Lire sur…")}
              </button>
              {cur && <button className="more-item" onClick={() => { setMoreOpen(false); onOpenSignalPath(); }}>
                <Icon name="sliders" size={18} /> {t("Signal path")}
              </button>}
              <button className="more-item" onClick={() => { setMoreOpen(false); onToggleDisplay(); }}>
                <Icon name="display" size={18} /> {t("Affichage plein écran")}
              </button>
              {cur && <button className="more-item" onClick={async () => {
                try {
                  const sh = await api.createShare("track", cur.id);
                  const url = api.shareUrl(sh.token);
                  await navigator.clipboard?.writeText(url).catch(() => {});
                  say(t("Lien de partage copié : {url}", { url }));
                  setMoreOpen(false);
                } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
              }}>
                <Icon name="share" size={18} /> {t("Partager la piste en cours")}
              </button>}
              <div className="more-sep" />
              <div className="more-label">{t("Périphérique audio")}</div>
              <div className="more-device">
                <select value={state?.audio_device ?? ""} onChange={(e) => act(() => api.selectDevice(e.target.value || null))} aria-label={t("Périphérique audio")}
                  title={devices.length === 0 ? t("Aucun périphérique de sortie détecté — si vous lancez le binaire Linux/WSL, les DAC USB Windows n'y sont pas visibles : lancez auris.exe sous Windows") : t("Périphérique audio")}>
                  <option value="">{t("DAC par défaut")}</option>
                  {devices.length === 0 && <option value="" disabled>{t("Aucun périphérique détecté")}</option>}
                  {devices.map((d) => <option key={d.name} value={d.name}>{deviceOptionLabel(d)}</option>)}
                </select>
                <button className="icon-btn" aria-label={t("Rechercher à nouveau les périphériques audio (DAC branché à chaud)")} title={t("Rechercher à nouveau les périphériques audio (DAC branché à chaud)")} onClick={() => refreshDevices()}><Icon name="refresh" size={16} /></button>
              </div>
            </div>
          </>
        )}
        {menuOpen && (
          <>
            <div className="menu-overlay" onClick={() => setMenuOpen(false)} />
            <div className="output-menu">
              <div className="out-title">{t("Lire sur…")}</div>
              <div className="out-grid">
                <button className={`out-tile ${hereActive ? "active" : ""}`}
                  onClick={() => { act(() => hereActive ? api.setOutput("local") : api.setOutput("browser", me), hereActive ? t("Sortie : DAC local") : t("Lecture dans ce navigateur")); setMenuOpen(false); }}>
                  <Icon name="speaker" size={30} />
                  <span>{hereActive ? t("Ce navigateur ✓") : t("Jouer ici")}</span>
                </button>
                <button className="out-tile" onClick={() => { say(t("Regroupement multiroom — prévu en v0.6")); setMenuOpen(false); }}>
                  <Icon name="group" size={30} />
                  <span>{t("Regroupement")}</span>
                </button>
                <button className={`out-tile ${castOpen || state?.output_mode === "cast" ? "active" : ""}`} onClick={() => setCastOpen((v) => !v)}>
                  <Icon name="cast" size={30} />
                  <span>{state?.output_mode === "cast" ? t("Cast actif ✓") : t("Caster")}</span>
                </button>
                <button className={`out-tile ${devOpen ? "active" : ""}`} onClick={() => { setDevOpen((v) => !v); loadClients(); }}>
                  <Icon name="devices" size={30} />
                  <span>{t("Autres dispositifs")}</span>
                </button>
              </div>
              {devOpen && (
                <DeviceList state={state} clients={clients} me={me}
                  onPick={(id) => {
                    const name = clients?.clients.find((c) => c.id === id)?.name ?? "";
                    act(() => id ? api.setOutput("browser", id) : api.setOutput("local"), id ? t("Lecture sur {name}", { name }) : t("Sortie : DAC local"));
                    setMenuOpen(false);
                  }} />
              )}
              {castOpen && (
                <CastDeviceList
                  state={state}
                  cast={cast}
                  onScan={async () => {
                    try {
                      const st = await api.castScan(true);
                      setCast(st);
                      if (st.error) say(st.error, "error");
                    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
                  }}
                  onPick={async (d) => {
                    try {
                      await api.castOutput(d.id);
                      const st = await api.castDevices();
                      setCast(st);
                      say(t("Cast vers {name}", { name: d.name }));
                    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
                  }}
                  onStop={async () => {
                    try {
                      await api.castStop();
                      const st = await api.castDevices();
                      setCast(st);
                      say(t("Cast arrêté — son sur le DAC local"));
                    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
                  }}
                />
              )}
            </div>
          </>
        )}
        {state?.current_format && <span className="badge hide-sm">{fmtFormat(state.current_format)}</span>}
        {state?.output_backend && <span className="badge hide-sm" title={t("Backend de sortie audio actuellement utilisé")}>{state.output_backend}</span>}
        {state?.volume_mode === "disabled"
          ? <span className="badge hide-sm" title={t("Volume géré par le DAC/ampli (bit-perfect)")}>{t("bit-perfect · vol. sur l'ampli")}</span>
          : (<>
            <input type="range" min={0} max={state?.max_volume ?? 100} value={state?.muted ? 0 : state?.volume ?? 100} aria-label={t("Volume")}
              onChange={(e) => act(() => api.volume(Number(e.target.value)))} />
            <span className="vol">{state?.muted ? 0 : state?.volume ?? 100}</span>
          </>)}
      </div>
    </footer>
  );
}

/// Panneau latéral « lecture en cours » (style Volumio) : onglets Pochette / Infos / Paroles.
/// Paroles synchronisées (LRC) avec ligne active suivie pendant la lecture.
