import { useCallback, useEffect, useState } from "react";
import { api, type Settings, type StreamCacheInfo } from "../../api";
import { Switch } from "../../components/Switch";
import { t } from "../../i18n";
import { Advanced, SetRow, StreamCacheRow, type SettingsSection, type ShowFn, type UpdateSettingsFn } from "./primitives";
import type { Say } from "../../components/Toast";

export function usePlaybackEqualizerSections({
  settings,
  updateSettings,
  say,
  show,
  forceOpen,
}: {
  settings: Settings | null;
  updateSettings: UpdateSettingsFn;
  say: Say;
  show: ShowFn;
  forceOpen: boolean;
}): SettingsSection[] {
  const [streamCache, setStreamCache] = useState<StreamCacheInfo | null>(null);
  const [streamCacheBusy, setStreamCacheBusy] = useState(false);

  const loadStreamCache = useCallback(async () => {
    try { setStreamCache(await api.streamCache()); }
    catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
  }, [say]);

  useEffect(() => {
    loadStreamCache();
    const timer = window.setInterval(loadStreamCache, 5000);
    return () => window.clearInterval(timer);
  }, [loadStreamCache]);

  if (!settings) return [];

  const p = settings.playback;
  const setPlayback = <K extends keyof Settings["playback"]>(k: K, v: Settings["playback"][K]) =>
    updateSettings((s) => ({ ...s, playback: { ...s.playback, [k]: v } }));

  const clearStreamCache = async () => {
    if (!window.confirm(t("Vider le cache des flux Archive.org ? La piste en cours sera conservée."))) return;
    setStreamCacheBusy(true);
    try {
      setStreamCache(await api.clearStreamCache());
      say(t("Cache nettoyé"));
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setStreamCacheBusy(false); }
  };

  // #215: expert playback settings (resampling, DSD/DoP mode) stay behind the Advanced drawer.
  const advPlayback = [
    show("Rééchantillonnage", "Autoriser la conversion de fréquence d'échantillonnage") && (
      <SetRow key="resampling" label="Rééchantillonnage" desc="Désactivé = bit-perfect, aucun resample (recommandé)">
        <Switch checked={p.resampling} label="rééchantillonnage" onChange={(v) => setPlayback("resampling", v)} />
      </SetRow>
    ),
    show("Lecture DSD", "DoP vers un DAC compatible, ou conversion en PCM") && (
      <SetRow key="dsd" label="Lecture DSD (DSF/DFF)" desc="DoP vers un DAC compatible, ou conversion en PCM haute fréquence. Natif (Linux, ALSA) : repli natif → DoP → PCM si le DAC refuse.">
        <select value={p.dsd_mode} onChange={(e) => setPlayback("dsd_mode", e.target.value as Settings["playback"]["dsd_mode"])}>
          <option value="dop">DSD over PCM (DoP)</option>
          <option value="native">DSD natif (Linux, ALSA)</option>
          <option value="pcm">Converti en PCM</option>
        </select>
      </SetRow>
    ),
  ].filter(Boolean) as React.ReactNode[];

  return [
    {
      icon: "play",
      title: t("Lecture"),
      rows: [
        show("Courbe de volume", "Logarithmique (naturelle) ou linéaire") && (
          <SetRow key="curve" label="Courbe de volume" desc="Logarithmique (naturelle) ou linéaire">
            <select value={p.volume_curve} onChange={(e) => setPlayback("volume_curve", e.target.value as Settings["playback"]["volume_curve"])}>
              <option value="logarithmic">Logarithmique (naturelle)</option>
              <option value="linear">Linéaire</option>
            </select>
          </SetRow>
        ),
        show("Volume maximal", "Le volume courant ne dépassera jamais cette valeur") && (
          <SetRow key="maxvol" label="Volume maximal" desc={`Actuellement ${p.max_volume} / 100`}>
            <div className="range-ctrl">
              <input type="range" min={1} max={100} value={p.max_volume} aria-label="Volume maximal"
                onChange={(e) => setPlayback("max_volume", Number(e.target.value))} />
              <span className="vol">{p.max_volume}</span>
            </div>
          </SetRow>
        ),
        show("Mode de volume", "Logiciel (dans Auris) ou désactivé = bit-perfect, volume sur le DAC/ampli") && (
          <SetRow key="volmode" label="Mode de volume" desc="Désactivé = bit-perfect : aucun traitement, gain 1.0, volume réglé sur le DAC/ampli">
            <select value={p.volume_mode} onChange={(e) => setPlayback("volume_mode", e.target.value as Settings["playback"]["volume_mode"])}>
              <option value="software">Logiciel (dans Auris)</option>
              <option value="disabled">Désactivé (bit-perfect)</option>
            </select>
          </SetRow>
        ),
        show("Lecture gapless", "Enchaînement sans trou entre pistes de même format") && (
          <SetRow key="gapless" label="Lecture gapless" desc="Enchaînement sans trou entre pistes de même format">
            <Switch checked={p.gapless} label="gapless" onChange={(v) => setPlayback("gapless", v)} />
          </SetRow>
        ),
        show("Cache des flux Archive.org", "Met en cache les pistes Archive.org en arrière-plan pour limiter les coupures") && (
          <StreamCacheRow
            key="stream-cache"
            enabled={p.stream_cache_enabled}
            streamCache={streamCache}
            busy={streamCacheBusy}
            onToggle={(v) => setPlayback("stream_cache_enabled", v)}
            onClear={clearStreamCache}
          />
        ),
        show("Fondu enchaîné", "Durée du crossfade entre deux pistes") && (
          <SetRow key="crossfade" label="Fondu enchaîné (crossfade)" desc="Superposition de la fin et du début des pistes (même format uniquement)">
            <div className="range-ctrl">
              <input type="range" min={0} max={12} step={0.5} value={p.crossfade_secs} aria-label="Fondu enchaîné"
                onChange={(e) => setPlayback("crossfade_secs", Number(e.target.value))} />
              <span className="vol">{p.crossfade_secs}s</span>
            </div>
          </SetRow>
        ),
        show("Normalisation du volume", "Niveau sonore homogène entre les pistes (loudness R128)") && (
          <SetRow key="loudness" label="Normalisation du volume (R128)" desc="Gain statique par piste (LUFS intégré) pour un niveau homogène — lancez l'analyse de la bibliothèque">
            <div style={{ display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
              <select value={p.loudness_target_lufs} aria-label="Cible LUFS"
                onChange={(e) => setPlayback("loudness_target_lufs", Number(e.target.value))}>
                <option value={-14}>-14 LUFS (streaming)</option>
                <option value={-16}>-16 LUFS</option>
                <option value={-23}>-23 LUFS (EBU R128)</option>
              </select>
              <Switch checked={p.loudness} label="loudness" onChange={(v) => setPlayback("loudness", v)} />
              <button className="btn ghost sm" onClick={() => api.loudnessScan()
                .then((r) => say(`${r.total} pistes à analyser (${r.cached} déjà en cache)`))
                .catch((e) => say(e instanceof Error ? e.message : String(e), "error"))}>
                {t("Analyser la bibliothèque")}
              </button>
            </div>
          </SetRow>
        ),
        show("Skip auto des pistes IA", "Saute automatiquement les pistes avec le badge IA") && (
          <SetRow key="skip_ai" label="Skip auto des pistes IA" desc="Saute automatiquement les pistes détectées comme générées par IA (badge IA, heuristique sur le titre)">
            <Switch checked={p.skip_ai} label="skip_ai" onChange={(v) => setPlayback("skip_ai", v)} />
          </SetRow>
        ),
        show("Titre introuvable", "Arrêter ou passer au suivant quand une piste de la file ne peut pas être résolue") && (
          <SetRow key="on_unresolvable" label={t("Titre introuvable")} desc={t("Quand une piste de la file ne peut pas être lue (copie introuvable) : arrêter la lecture ou passer au suivant, avec un délai croissant anti-rafale")}>
            <select value={p.on_unresolvable} onChange={(e) => setPlayback("on_unresolvable", e.target.value as Settings["playback"]["on_unresolvable"])}>
              <option value="stop">{t("Arrêter la lecture")}</option>
              <option value="skip">{t("Passer au suivant")}</option>
            </select>
          </SetRow>
        ),
        <SetRow key="karaoke" label={t("Karaoké « Sing »")} desc={t("Atténue la voix lead (canal central) en DSP local — désactivé = bit-perfect, aucun resampling")}>
          <Switch checked={p.karaoke} label="karaoké" onChange={(v) => setPlayback("karaoke", v)} />
          {p.karaoke && (
            <div className="range-ctrl">
              <input type="range" min={0} max={100} value={p.karaoke_intensity} aria-label={t("Intensité karaoké")}
                onChange={(e) => setPlayback("karaoke_intensity", Number(e.target.value))} />
              <span className="vol">{p.karaoke_intensity}%</span>
            </div>
          )}
        </SetRow>,
        <SetRow key="automix" label={t("Automix")} desc={t("Fondu enchaîné aligné sur le beat (BPM des deux pistes) avec tempo-stretch léger — désactivé = lecture inchangée")}>
          <Switch checked={p.automix} label="Automix" onChange={(v) => setPlayback("automix", v)} />
          {p.automix && (
            <div className="range-ctrl">
              <input type="range" min={0} max={12} value={p.automix_max_secs} aria-label={t("Durée max du fondu Automix")}
                onChange={(e) => setPlayback("automix_max_secs", Number(e.target.value))} />
              <span className="vol">{p.automix_max_secs} s</span>
            </div>
          )}
        </SetRow>,
        advPlayback.length > 0 && (
          <Advanced key="adv-playback" forceOpen={forceOpen}>{advPlayback}</Advanced>
        ),
        show("Minuterie de sommeil", "Pause automatique après N minutes de lecture (one-shot)") && (
          <SetRow key="sleep" label="Minuterie de sommeil" desc="Pause automatique après N minutes (one-shot, réarmable)">
            <select value={p.sleep_timer?.toString() ?? ""} onChange={(e) => setPlayback("sleep_timer", e.target.value === "" ? null : Number(e.target.value))}>
              <option value="">Désactivée</option>
              {[15, 30, 45, 60, 90, 120].map((m) => <option key={m} value={m}>{m} min</option>)}
            </select>
          </SetRow>
        ),
        show("Réveil", "Relance la lecture à une heure donnée (heure locale)") && (
          <SetRow key="wake" label="Réveil" desc="Relance la lecture à l'heure indiquée (heure locale)">
            <input type="time" value={p.wake_time ?? ""} style={{ width: 130 }}
              onChange={(e) => setPlayback("wake_time", e.target.value || null)} />
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "sliders",
      title: t("Égaliseur"),
      rows: [
        show("Égaliseur paramétrique", "10 bandes, ±20 dB, appliqué en temps réel (DAC et « Jouer ici »)") && (
          <SetRow key="eq" label="Égaliseur paramétrique" desc="10 bandes ISO (31 Hz – 16 kHz), ±20 dB, appliqué à chaud sur le flux PCM">
            <Switch checked={p.eq.enabled} label="égaliseur" onChange={(v) => setPlayback("eq", { ...p.eq, enabled: v })} />
          </SetRow>
        ),
        p.eq.enabled && show("Bandes de l'égaliseur", "Gain de chaque bande en dB") && (
          <div key="eqbands" className="eq-grid">
            {p.eq.bands.map((b, i) => (
              <div key={b.freq_hz} className="eq-band">
                <input type="range" min={-20} max={20} step={0.5} value={b.gain_db} aria-label={`Bande ${b.freq_hz} Hz`}
                  onChange={(e) => {
                    const gain = Number(e.target.value);
                    const bands = p.eq.bands.map((x, j) => (j === i ? { ...x, gain_db: gain } : x));
                    setPlayback("eq", { ...p.eq, bands });
                  }} />
                <span className="eq-gain">{b.gain_db > 0 ? `+${b.gain_db}` : `${b.gain_db}`} dB</span>
                <span className="eq-freq">{b.freq_hz >= 1000 ? `${b.freq_hz / 1000}k` : b.freq_hz}</span>
              </div>
            ))}
            <button className="btn ghost sm" onClick={() => setPlayback("eq", { ...p.eq, bands: p.eq.bands.map((b) => ({ ...b, gain_db: 0 })) })}>Tout remettre à plat</button>
          </div>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
  ];
}
