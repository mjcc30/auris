import { useCallback, useEffect, useState } from "react";
import { Icon } from "../../Icon";
import {
  api,
  fmtMix,
  fmtTime,
  type CamillaSettings,
  type CamillaStatusResponse,
  type DopStatus,
  type RipStatus,
  type Settings,
  type SpotStatus,
  type SpotifySettings,
} from "../../api";
import { SecretInput } from "../../components/SecretInput";
import { Switch } from "../../components/Switch";
import { t } from "../../i18n";
import { Advanced, SetRow, sameDevice, type UpdateSettingsFn } from "./primitives";

// Windows USB DAC DoP / WASAPI configuration card.
export function DopWindowsCard({
  dop,
  loadDop,
  forceOpen,
  say,
}: {
  dop: DopStatus;
  loadDop: () => void;
  forceOpen: boolean;
  say: (m: string) => void;
}) {
  const [dopRate, setDopRate] = useState(176400);
  const [dopBusy, setDopBusy] = useState(false);
  const devName = dop.current_device;
  const dev = dop.devices.find((d) => devName != null && sameDevice(d.name, devName)) ?? dop.devices[0] ?? null;
  const mix = dev?.mix ?? null;
  const def = dev?.default_format ?? null;
  // Ready when exclusive mode bypasses the Windows mixer or Default Format matches integer PCM at carrier rate.
  const ok = dop.exclusive_enabled || (def != null && !def.is_float && def.rate === dopRate);

  return (
    <section className="set-card">
      <h2>DoP — lecture DSD sur DAC USB (Windows)</h2>
      <SetRow label="État WASAPI du DAC"
        desc={dev ? `${dev.name} — mix actuel : ${fmtMix(mix)} ; format adopté au prochain rebranchement : ${fmtMix(def)}` : "Aucun périphérique audio détecté"}>
        {mix && <span className={`pill ${ok ? "ok" : "warn"}`}>{ok ? `Prêt DoP ${dopRate / 1000} kHz` : "DoP non actif"}</span>}
      </SetRow>
      <Advanced forceOpen={forceOpen}>
        <SetRow label="Mode exclusif WASAPI (bit-perfect)"
          desc={dop.exclusive_supported
            ? "Le DAC est ouvert en mode EXCLUSIF : aucun moteur audio Windows entre auris et le pilote, le flux arrive intact (PCM natif au format de la source, ou trames DoP). Si le DAC refuse, retour automatique au mode partagé."
            : "Ce périphérique n'accepte aucun format en mode exclusif — le mode partagé (cpal) est utilisé."}>
          <Switch checked={dop.exclusive_enabled} label="Mode exclusif WASAPI"
            onChange={async (v) => {
              try { await api.setExclusive(v); loadDop(); say(v ? "Mode exclusif WASAPI activé (bit-perfect)" : "Mode exclusif désactivé — mode partagé"); }
              catch (e) { say(e instanceof Error ? e.message : String(e)); }
            }} />
        </SetRow>
        <SetRow label="Porteuse DoP à appliquer"
          desc="Écrit le Default Format du DAC en PCM 24 bits à cette fréquence (à faire au repos, sans lecture en cours). Devient effectif au rebranchement du DAC ou au redémarrage du service Audio Windows.">
          <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
            <select value={dopRate} onChange={(e) => setDopRate(Number(e.target.value))}>
              <option value={176400}>DSD64 → 24 bits / 176400 Hz</option>
              <option value={352800}>DSD128 → 24 bits / 352800 Hz</option>
            </select>
            <button className="btn sm" disabled={dopBusy} onClick={async () => {
              setDopBusy(true);
              try { say((await api.dopSetup(dopRate, dop.current_device)).message); loadDop(); }
              catch (e) { say(e instanceof Error ? e.message : String(e)); }
              finally { setDopBusy(false); }
            }}>{dopBusy ? "…" : `Appliquer 24 bits / ${dopRate} Hz`}</button>
          </div>
        </SetRow>
        <SetRow label="Appliquer maintenant"
          desc="Redémarre le service Audio Windows (invite UAC) pour adopter le format sans rebrancher le DAC. Alternative : rebrancher le câble USB du DAC.">
          <button className="btn sm" disabled={dopBusy} onClick={async () => {
            setDopBusy(true);
            try { say((await api.restartAudio()).message); loadDop(); }
            catch (e) { say(e instanceof Error ? e.message : String(e)); }
            finally { setDopBusy(false); }
          }}>Redémarrer Audio Windows</button>
        </SetRow>
      </Advanced>
    </section>
  );
}

// Spotify Connect (librespot) card (#24).
export function SpotifyCard({ settings, updateSettings, say }: {
  settings: Settings;
  updateSettings: UpdateSettingsFn;
  say: (m: string) => void;
}) {
  const sp = settings.spotify;
  const [st, setSt] = useState<SpotStatus | null>(null);
  const [busy, setBusy] = useState("");
  const load = useCallback(() => { api.spotifyStatus().then(setSt).catch(() => { }); }, []);
  useEffect(() => {
    load();
    const iv = setInterval(() => {
      setSt((cur) => {
        if (cur?.running) load();
        return cur;
      });
    }, 3000);
    return () => clearInterval(iv);
  }, [load]);
  const set = <K extends keyof SpotifySettings>(k: K, v: SpotifySettings[K]) =>
    updateSettings((s) => ({ ...s, spotify: { ...s.spotify, [k]: v } }));

  const run = async (label: string, fn: () => Promise<SpotStatus>) => {
    setBusy(label);
    try { setSt(await fn()); say(`${label} OK`); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); load(); }
  };

  return (
    <section className="set-card">
      <h2>{t("Spotify Connect")} — librespot</h2>
      <SetRow label="Spotify Connect" desc="Auris apparaît comme enceinte dans l'app Spotify (compte Spotify requis). À la lecture, Auris met sa propre file en pause.">
        <Switch checked={sp.enabled} label="Spotify Connect" onChange={(v) => set("enabled", v)} />
      </SetRow>
      <SetRow label="Compte Spotify" desc="Identifiants (auth legacy) ou chemin vers un credentials.json librespot (recommandé, OAuth)">
        <div style={{ display: "flex", flexDirection: "column", gap: 6, alignItems: "flex-end" }}>
          <input type="text" value={sp.username} placeholder="nom d'utilisateur" style={{ width: 280 }}
            onChange={(e) => set("username", e.target.value)} />
          <SecretInput value={sp.password} placeholder="mot de passe (ou vide si credentials.json)" ariaLabel="Spotify password" style={{ width: 280 }}
            onSave={(v) => set("password", v)} />
          <input type="text" value={sp.credentials_path} placeholder="chemin credentials.json (optionnel)" style={{ width: 280 }}
            onChange={(e) => set("credentials_path", e.target.value)} />
        </div>
      </SetRow>
      <SetRow label="Nom de l'enceinte" desc={`Affiché dans l'app Spotify (défaut : ${settings.system.device_name})`}>
        <input type="text" value={sp.device_name} placeholder={settings.system.device_name} style={{ width: 220 }}
          onChange={(e) => set("device_name", e.target.value)} />
      </SetRow>
      <SetRow label="Débit" desc="Qualité du flux Spotify">
        <select value={sp.bitrate} onChange={(e) => set("bitrate", Number(e.target.value))} style={{ width: 120 }}>
          <option value={96}>96 kbps</option>
          <option value={160}>160 kbps</option>
          <option value={320}>320 kbps</option>
        </select>
      </SetRow>
      <SetRow label="Sortie audio de librespot" desc="Backend librespot (vide = auto) et périphérique ALSA (backend alsa)">
        <div style={{ display: "flex", gap: 6 }}>
          <input type="text" value={sp.backend} placeholder="auto (alsa/rodio)" style={{ width: 150 }}
            onChange={(e) => set("backend", e.target.value)} />
          <input type="text" value={sp.alsa_device} placeholder="default" style={{ width: 110 }}
            onChange={(e) => set("alsa_device", e.target.value)} />
        </div>
      </SetRow>
      <SetRow label="État" desc={!st
        ? t("Chargement…")
        : !st.available
          ? "librespot introuvable dans le PATH — installez-le (ex. `apt install librespot` ou binaire GitHub) ou définissez AURIS_LIBRESPOT_BIN"
          : `${st.version ? `librespot ${st.version} · ` : "librespot · "}${st.backend || "auto"} · ${st.bitrate} kbps${st.last_event ? ` · dernier événement : ${st.last_event}` : ""}${st.track_id ? ` · ${st.track_id}` : ""}${st.error ? ` · ${st.error}` : ""}`}>
        <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
          {st && (
            <span className={`pill ${st.error ? "warn" : st.running ? "ok" : ""}`}>
              {st.running ? `En ligne (pid ${st.pid ?? "?"})` : st.available ? "Arrêté" : "Indisponible"}
            </span>
          )}
          <button className="btn sm" disabled={!sp.enabled || !st?.available || st?.running || busy !== ""}
            onClick={() => run("Démarrage", () => api.spotifyStart())}>
            <Icon name="play" size={16} /> {t("Démarrer")}
          </button>
          <button className="btn danger sm" disabled={!st?.running || busy !== ""} onClick={() => run("Arrêt", () => api.spotifyStop())}>
            {t("Arrêter")}
          </button>
        </div>
      </SetRow>
      {st && st.log.length > 0 && (
        <SetRow label="Journal librespot" desc="200 dernières lignes">
          <pre className="logs" style={{ maxWidth: 560, maxHeight: 180, margin: 0 }}>{st.log.slice(-30).join("\n")}</pre>
        </SetRow>
      )}
    </section>
  );
}

// CamillaDSP convolution / room-correction bridge card (#82).
export function CamillaCard({ settings, updateSettings, say }: {
  settings: Settings;
  updateSettings: UpdateSettingsFn;
  say: (m: string) => void;
}) {
  const ca = settings.camilla;
  const [st, setSt] = useState<CamillaStatusResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(() => { api.camillaStatus().then(setSt).catch(() => { }); }, []);
  useEffect(() => { load(); }, [load]);
  const set = <K extends keyof CamillaSettings>(k: K, v: CamillaSettings[K]) =>
    updateSettings((s) => ({ ...s, camilla: { ...s.camilla, [k]: v } }));

  const live = st?.live ?? null;
  const profiles = live?.profiles ?? [];
  const currentProfile = ca.profile ?? live?.active_profile ?? "";
  const statusPill = !ca.enabled
    ? <span className="pill">Désactivé</span>
    : !live
      ? <span className="pill">…</span>
      : live.reachable
        ? <span className="pill ok">Joignable{live.version ? ` · v${live.version}` : ""}{live.state ? ` · ${live.state}` : ""}</span>
        : <span className="pill warn">Injoignable{live.error ? ` — ${live.error}` : ""}</span>;

  return (
    <section className="set-card">
      <h2>CamillaDSP — convolution / correction de pièce</h2>
      <SetRow label="Déléguer le DSP à CamillaDSP"
        desc="Quand une instance CamillaDSP est joignable, Auris lui route le flux (le DSP interne EQ/loudness est alors court-circuité) : filtres FIR, convolution, correction de pièce. Sinon, repli sur le DSP interne.">
        <Switch checked={ca.enabled} label="Pont CamillaDSP" onChange={(v) => set("enabled", v)} />
      </SetRow>
      <SetRow label="Mode de pont" desc="Loopback : le flux va sur le périphérique de capture de CamillaDSP (ex. boucle ALSA « camilladsp »). Pipe : PCM brut f32le écrit dans un FIFO. Websocket : contrôle du profil uniquement, la chaîne audio reste interne.">
        <select value={ca.mode} onChange={(e) => set("mode", e.target.value as CamillaSettings["mode"])}>
          <option value="loopback">Loopback (périphérique de capture)</option>
          <option value="pipe">Pipe nommé (FIFO)</option>
          <option value="websocket">Websocket seul (contrôle)</option>
        </select>
      </SetRow>
      <SetRow label="Websocket CamillaDSP" desc="API de contrôle de CamillaDSP (port 1234 par défaut)">
        <input type="text" value={ca.ws_url} placeholder="ws://127.0.0.1:1234" style={{ width: 260 }}
          onChange={(e) => set("ws_url", e.target.value)} />
      </SetRow>
      {ca.mode !== "websocket" && (
        <SetRow label={ca.mode === "pipe" ? "FIFO de capture" : "Périphérique de capture"}
          desc={ca.mode === "pipe"
            ? "Chemin du FIFO lu par CamillaDSP (capture File/RawFile, format FLOAT32LE à la cadence du flux)"
            : "Nom du périphérique audio que CamillaDSP écoute en capture (ex. « camilladsp » avec une boucle ALSA), affiché aussi dans la liste des périphériques audio"}>
          <input type="text" value={ca.capture_device} placeholder={ca.mode === "pipe" ? "/tmp/camilla.fifo" : "camilladsp"} style={{ width: 260 }}
            onChange={(e) => set("capture_device", e.target.value)} />
        </SetRow>
      )}
      <SetRow label="Repli sur le DSP interne" desc="Si CamillaDSP est injoignable ou le périphérique de capture indisponible : lecture sur la sortie normale avec l'EQ interne, plutôt que silence">
        <Switch checked={ca.fallback_internal} label="Repli DSP interne" onChange={(v) => set("fallback_internal", v)} />
      </SetRow>
      <SetRow label="Profil CamillaDSP" desc={live?.active_profile ? `Profil actif côté CamillaDSP : ${live.active_profile}` : "Sélectionnez le profil (fichier de config) à activer — ex. correction de pièce « salon »"}>
        <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
          <select value={currentProfile} disabled={!live?.reachable || busy} style={{ minWidth: 200 }}
            onChange={async (e) => {
              const name = e.target.value;
              setBusy(true);
              try {
                const r = await api.camillaProfile(name);
                setSt(r);
                await updateSettings((s) => ({ ...s, camilla: { ...s.camilla, profile: name || null } }));
                say(name ? `Profil « ${name} » activé sur CamillaDSP` : "Profil CamillaDSP désélectionné");
              } catch (err) { say(err instanceof Error ? err.message : String(err)); load(); }
              finally { setBusy(false); }
            }}>
            {currentProfile === "" && <option value="">(profil courant de CamillaDSP)</option>}
            {profiles.map((p) => <option key={p} value={p}>{p}</option>)}
            {currentProfile !== "" && !profiles.includes(currentProfile) && <option value={currentProfile}>{currentProfile}</option>}
          </select>
        </div>
      </SetRow>
      <SetRow label="État" desc={st
        ? `Sortie courante : ${st.device ?? "—"}${st.delegated ? " · DSP délégué à CamillaDSP" : " · DSP interne"}`
        : t("Chargement…")}>
        <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
          {statusPill}
          {st?.delegated && <span className="pill ok">Flux délégué{st.engine.active_profile ? ` · ${st.engine.active_profile}` : ""}</span>}
          <button className="btn sm" disabled={busy} onClick={async () => {
            setBusy(true);
            try { setSt(await api.camillaRefresh()); say("CamillaDSP re-sondé"); }
            catch (e) { say(e instanceof Error ? e.message : String(e)); }
            finally { setBusy(false); }
          }}>{t("Re-sonder")}</button>
        </div>
      </SetRow>
    </section>
  );
}

// CD ripping card via whipper (#27).
export function RipCdCard({ say }: { say: (m: string) => void }) {
  const [st, setSt] = useState<RipStatus | null>(null);
  const [busy, setBusy] = useState("");
  const load = useCallback(() => { api.ripStatus().then(setSt).catch(() => { }); }, []);
  useEffect(() => {
    load();
    const iv = setInterval(() => {
      setSt((cur) => {
        if (cur && (cur.phase === "ripping" || cur.phase === "info")) load();
        return cur;
      });
    }, 2000);
    return () => clearInterval(iv);
  }, [load]);

  const run = async (label: string, fn: () => Promise<RipStatus>) => {
    setBusy(label);
    try { setSt(await fn()); say(`${label} OK`); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); load(); }
  };

  const ripping = st?.phase === "ripping" || st?.phase === "info";
  const phaseLabel: Record<string, string> = {
    idle: "Prêt", info: "Analyse du CD…", ripping: "Rip en cours…", done: "Terminé", error: "Erreur",
  };
  return (
    <section className="set-card">
      <h2>{t("Rip CD")} — whipper</h2>
      {!st && <div className="empty">{t("Chargement…")}</div>}
      {st && (
        <>
          <SetRow label="État" desc={!st.whipper_available
            ? "whipper introuvable dans le PATH — installez-le (ex. `apt install whipper`) pour activer le rip CD"
            : `${st.whipper_version || "whipper"} détecté${st.device ? ` · lecteur : ${st.device}` : ""}${st.output_dir ? ` · sortie : ${st.output_dir}` : ""}`}>
            <span className={`pill ${st.phase === "error" ? "warn" : st.phase === "done" ? "ok" : ""}`}>{t(phaseLabel[st.phase] ?? st.phase)}</span>
          </SetRow>
          <SetRow label="Actions" desc="Analyser lit la table des matières ; Ripper lance whipper (AccurateRip) dans la première source locale active">
            <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
              <button className="btn ghost sm" disabled={!st.whipper_available || ripping || busy !== ""} onClick={() => run("Analyse", () => api.ripInfo(st.device))}>
                <Icon name="refresh" size={16} /> {t("Analyser le CD")}
              </button>
              <button className="btn sm" disabled={!st.whipper_available || ripping || busy !== ""} onClick={() => run("Rip", () => api.ripStart(st.device))}>
                <Icon name="disc" size={16} /> {t("Ripper le CD")}
              </button>
              <button className="btn danger sm" disabled={!ripping || busy !== ""} onClick={() => run("Arrêt", () => api.ripStop())}>{t("Arrêter")}</button>
              <button className="btn ghost sm" disabled={busy !== ""} onClick={async () => { try { const r = await api.ripEject(st.device); say(r.ok ? "Tiroir éjecté" : `Éjection échouée : ${r.stderr}`); } catch (e) { say(e instanceof Error ? e.message : String(e)); } }}>{t("Éjecter")}</button>
            </div>
          </SetRow>
          {(ripping || st.progress > 0) && (
            <SetRow label="Progression" desc={st.total_tracks > 0 ? `Piste ${st.current_track}/${st.total_tracks}` : ""}>
              <div className="rip-progress" style={{ width: 220 }}>
                <div className="rip-progress-fill" style={{ width: `${Math.min(100, st.progress)}%` }} />
              </div>
              <span className="badge">{Math.round(st.progress)} %</span>
            </SetRow>
          )}
          {st.toc.length > 0 && (
            <SetRow label="Table des matières" desc={`${st.toc.length} piste(s)`}>
              <div style={{ maxHeight: 160, overflowY: "auto", minWidth: 260 }}>
                {st.toc.map((tr) => (
                  <div key={tr.n} className="browse-row" style={{ cursor: "default", padding: "4px 8px" }}>
                    <span className="row-ico"><Icon name="note" size={16} /></span>
                    <span className="name">{tr.n}. {tr.title ?? ""}</span>
                    <span className="meta">{fmtTime(tr.duration_secs)}</span>
                  </div>
                ))}
              </div>
            </SetRow>
          )}
          {st.error && <SetRow label="Erreur" desc={st.error}><span className="pill warn">!</span></SetRow>}
          {st.log.length > 0 && (
            <SetRow label="Journal whipper" desc="Dernières lignes de sortie">
              <pre className="logs" style={{ maxHeight: 140, minWidth: 320 }}>{st.log.slice(-30).join("\n")}</pre>
            </SetRow>
          )}
        </>
      )}
    </section>
  );
}
