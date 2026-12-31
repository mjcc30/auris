import { useCallback, useEffect, useState } from "react";
import { Icon } from "../../Icon";
import {
  api,
  fmtBytes,
  type Settings,
  type StorageInfo,
  type SystemInfo,
  type UpdateInfo,
  type YtdlpStatus,
} from "../../api";
import { SecretInput } from "../../components/SecretInput";
import { UpdateModal } from "../../components/UpdateModal";
import { t } from "../../i18n";
import { bugReportUrl, versionName } from "../../text";
import { InstallRow } from "./InstallRow";
import { SetRow, type SettingsSection, type ShowFn, type UpdateSettingsFn } from "./primitives";
import type { Say } from "../../components/Toast";

export function useSystemSection({
  settings,
  system,
  updateSettings,
  refresh,
  say,
  show,
}: {
  settings: Settings | null;
  system: SystemInfo | null;
  updateSettings: UpdateSettingsFn;
  refresh: () => Promise<void>;
  say: Say;
  show: ShowFn;
}): { section: SettingsSection | null; modals: React.ReactNode } {
  const [storage, setStorage] = useState<StorageInfo | null>(null);
  const [logs, setLogs] = useState<string | null>(null);
  const [busy, setBusy] = useState("");
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [needsRestart, setNeedsRestart] = useState(false);
  const [updOpen, setUpdOpen] = useState(false);
  const [ytdlp, setYtdlp] = useState<YtdlpStatus | null>(null);

  const loadUpdate = useCallback(() => { api.updateCheck().then(setUpdate).catch(() => { }); }, []);
  const loadYtdlp = useCallback(() => { api.ytdlpStatus().then(setYtdlp).catch(() => { }); }, []);

  useEffect(() => {
    api.systemStorage().then(setStorage).catch(() => { });
  }, []);
  useEffect(() => {
    loadUpdate();
    loadYtdlp();
  }, [loadUpdate, loadYtdlp]);

  if (!settings) return { section: null, modals: null };

  const sy = settings.system;
  const setSystem = <K extends keyof Settings["system"]>(k: K, v: Settings["system"][K]) =>
    updateSettings((s) => ({ ...s, system: { ...s.system, [k]: v } }));

  const power = async (fn: () => Promise<unknown>, label: string) => {
    setBusy(label);
    try { await fn(); say(`${label} demandé`); }
    catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setBusy(""); }
  };

  const reset = async () => {
    if (!window.confirm("Reset usine : bibliothèque, playlists, sources et réglages seront remis à zéro. Continuer ?")) return;
    setBusy("reset");
    try {
      await api.systemReset();
      say("Reset effectué — redémarrage recommandé");
      await refresh();
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setBusy(""); }
  };

  const setChannel = async (ch: string) => {
    setBusy("update-channel");
    try {
      await api.updateSetChannel(ch);
      setNeedsRestart(false);
      setUpdate(null);
      await loadUpdate();
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setBusy(""); }
  };

  const restartAuris = async () => {
    setBusy("update-restart");
    try {
      const r = await api.updateRestart();
      say(r.message ?? (r.ok ? t("Auris redémarré") : t("Redémarrage impossible")), r.ok ? undefined : "error");
      if (r.ok) setNeedsRestart(false);
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setBusy(""); }
  };

  const installYtdlp = async () => {
    setBusy("ytdlp");
    try {
      const r = await api.ytdlpInstall();
      if (r.installed) say(t("yt-dlp {v} installé dans {p}", { v: r.version ?? r.release ?? "?", p: r.path ?? "" }));
      else say(r.error ?? t("Installation de yt-dlp échouée"), "error");
      loadYtdlp();
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setBusy(""); }
  };

  const latest = versionName(update?.latest_version || "?");
  const current = versionName(update?.current_version || "?");

  const section: SettingsSection = {
    icon: "gear",
    title: t("Système"),
    badge: update?.update_available ? t("{latest} disponible", { latest }) : undefined,
    rows: [
      // #418: single "Update" row showing installed version, check status, channel, and modal trigger.
      show("Mise à jour", "Version installée et dernière version disponible — vérifier et installer") && (
        <SetRow key="update" label="Mise à jour"
          desc={`${system ? `v${system.version} · ${system.git} · compilé le ${system.build_time}` : "chargement…"} — ${update
              ? update.error
                ? t("Vérification impossible : {err}", { err: update.error })
                : `${update.update_available
                  ? `${latest} disponible (installée : ${current})`
                  : `À jour — ${current} (dernière : ${latest})`} · canal ${update.channel ?? "stable"}`
              : t("vérification…")}`}>
          <select
            aria-label={t("Canal de mise à jour")}
            value={update?.channel ?? "stable"}
            disabled={busy === "update-channel"}
            onChange={(e) => setChannel(e.target.value)}
          >
            <option value="stable">stable</option>
            <option value="nightly">nightly</option>
          </select>
          <button className="btn sm" title={t("Vérifier et installer la dernière version d'Auris")} onClick={() => { refresh().catch(() => { }); setUpdOpen(true); }}>
            <Icon name="download" size={16} /> {t("Mettre à jour")}
          </button>
          {needsRestart && (
            <button className="btn sm" disabled={busy === "update-restart"} onClick={restartAuris}>
              <Icon name="refresh" size={16} /> {busy === "update-restart" ? "…" : t("Redémarrer Auris")}
            </button>
          )}
        </SetRow>
      ),
      show("yt-dlp", "Binaire externe pour la source YouTube — statut et téléchargement") && (
        <SetRow key="ytdlp" label="yt-dlp (YouTube)"
          desc={ytdlp
            ? ytdlp.installed
              ? `installé — v${ytdlp.version} (${ytdlp.source === "data" ? "géré par Auris" : ytdlp.source === "env" ? "AURIS_YTDLP" : "PATH"}) : ${ytdlp.path}`
              : `non trouvé (cherché : ${ytdlp.path}) — « Télécharger » l'installe dans ${ytdlp.managed_path}`
            : "vérification…"}>
          <button className="btn ghost sm" disabled={busy === "ytdlp"} onClick={installYtdlp}>
            <Icon name="download" size={16} /> {busy === "ytdlp" ? "…" : t("Télécharger")}
          </button>
        </SetRow>
      ),
      show("Installer l'app", "Ajouter Auris à l'écran d'accueil (PWA)") && <InstallRow key="install" say={say} />,
      show("Nom de l'appareil", "Nom affiché sur le réseau et dans l'interface") && (
        <SetRow key="devname" label="Nom de l'appareil" desc="Nom affiché sur le réseau (découverte LAN)">
          <input type="text" value={sy.device_name} style={{ width: 220 }}
            onChange={(e) => setSystem("device_name", e.target.value)} />
        </SetRow>
      ),
      show("Fuseau horaire", "Fuseau horaire IANA, ex. Europe/Paris") && (
        <SetRow key="tz" label="Fuseau horaire" desc="Format IANA, ex. Europe/Paris (cosmétique)">
          <input type="text" value={sy.timezone ?? ""} placeholder="Europe/Paris" style={{ width: 220 }}
            onChange={(e) => setSystem("timezone", e.target.value.trim() || null)} />
        </SetRow>
      ),
      show("Token d'accès", "Protéger l'UI et l'API par un token (exposition LAN/internet)") && (
        <SetRow key="token" id="set-access-token" label="Token d'accès" desc="Si renseigné, un login est demandé à l'ouverture (session 30 jours). Laisser vide = inchangé ; « Retirer » = suppression.">
          <SecretInput value={sy.access_token} placeholder={t("aucun token")} style={{ width: 220 }} trim
            onSave={(v) => setSystem("access_token", v)} />
        </SetRow>
      ),
      show("Se déconnecter", "Ferme la session courante (token d'accès)") && sy.access_token && (
        <SetRow key="logout" label="Session" desc="Ferme la session de connexion courante">
          <button className="btn ghost sm" onClick={async () => { try { await api.authLogout(); } catch { /* ignore */ } location.reload(); }}>{t("Se déconnecter")}</button>
        </SetRow>
      ),
      show("Stockage", "Espace utilisé par les données Auris") && (
        <SetRow key="storage" label="Stockage" desc={storage ? `${fmtBytes(storage.used_bytes)} utilisés sur ${fmtBytes(storage.total_bytes)} (libre ${fmtBytes(storage.free_bytes)}) — ${storage.data_dir}` : "chargement…"}>
          <button className="btn ghost sm" onClick={() => api.systemStorage().then(setStorage).catch((e) => say(String(e), "error"))}><Icon name="refresh" size={16} /> Actualiser</button>
        </SetRow>
      ),
      show("Journaux", "Dernières lignes du journal Auris") && (
        <SetRow key="logs" label="Journaux" desc="400 dernières lignes du fichier de logs">
          <button className="btn ghost sm" onClick={async () => { try { setLogs(await api.systemLogs()); } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); } }}><Icon name="list" size={16} /> Voir les logs</button>
        </SetRow>
      ),
      show("Signaler un bug", "Rapport de bug guidé sur GitHub, pré-rempli (version, OS, sortie)") && (
        <SetRow key="bug" label="Signaler un bug" desc="Formulaire GitHub pré-rempli — pensez à joindre les logs (Journaux ci-dessus, censurés)">
          <button className="btn ghost sm" onClick={() => window.open(bugReportUrl(system), "_blank", "noopener")}><Icon name="bug" size={16} /> Ouvrir le rapport</button>
        </SetRow>
      ),
      show("Reset usine", "Supprime bibliothèque, playlists, sources et réglages") && (
        <SetRow key="reset" label="Reset usine" desc="Bibliothèque, playlists, sources et réglages remis à zéro (redémarrage recommandé)">
          <button className="btn danger sm" disabled={busy === "reset"} onClick={reset}>{busy === "reset" ? "…" : "Reset usine"}</button>
        </SetRow>
      ),
      show("Redémarrer", "Redémarre la machine hôte (nécessite power_control = true)") && (
        <SetRow key="reboot" label="Redémarrer" desc="Nécessite `power_control = true` dans config.toml">
          <button className="btn ghost sm" disabled={busy === "Redémarrer"} onClick={() => power(api.reboot, "Redémarrer")}>Redémarrer</button>
        </SetRow>
      ),
      show("Éteindre", "Éteint la machine hôte (nécessite power_control = true)") && (
        <SetRow key="shutdown" label="Éteindre" desc="Nécessite `power_control = true` dans config.toml">
          <button className="btn ghost sm" disabled={busy === "Éteindre"} onClick={() => power(api.shutdown, "Éteindre")}>Éteindre</button>
        </SetRow>
      ),
    ].filter(Boolean) as React.ReactNode[],
  };

  const modals = (
    <>
      {logs !== null && (
        <div className="modal-bg" onClick={() => setLogs(null)}>
          <div className="modal wide" onClick={(e) => e.stopPropagation()}>
            <div className="modal-head">
              <h2>Journaux Auris</h2>
              <button className="icon-btn" onClick={() => setLogs(null)}><Icon name="close" size={20} /></button>
            </div>
            <pre className="logs">{logs}</pre>
          </div>
        </div>
      )}
      {updOpen && (
        <UpdateModal initialInfo={update} refreshOnOpen
          onClose={() => setUpdOpen(false)}
          onInstalled={(i) => { setNeedsRestart(true); setUpdate(i); loadUpdate(); }}
          onRestarted={() => { setNeedsRestart(false); setUpdOpen(false); }}
          say={say} />
      )}
    </>
  );

  return { section, modals };
}
