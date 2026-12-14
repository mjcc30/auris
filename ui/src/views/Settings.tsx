import { Icon } from "../Icon";
import { api, fmtBytes, fmtMix, fmtTime, type BluetoothSettings, type BtStatus, type CamillaSettings, type CamillaStatusResponse, type DopStatus, type NetInterface, type Packs, type RipStatus, type Settings, type ShareLink, type SpotStatus, type SpotifySettings, type StorageInfo, type StreamCacheInfo, type SystemInfo, type UpdateInfo, type YtdlpStatus, type ModulesSettings, type ThemeCatalogResponse, type ThemePackManifest } from "../api";
import { BackgroundCards, ThemeCards } from "../components/AppearanceCards";
import { Switch } from "../components/Switch";
import { UpdateModal } from "../components/UpdateModal";
import { t } from "../i18n";
import { ACCENT_PRESETS, bugReportUrl } from "../text";
import { TEXT_SCALE_LABELS, TEXT_SCALE_LEVELS } from "../textscale";
import { CORE_MODULES, filterThemes, themeSettingValue } from "../themeCatalog";
import { useCallback, useEffect, useId, useRef, useState } from "react";

export function SetRow({ label, desc, children }: { label: string; desc?: string; children: React.ReactNode }) {
  const labelId = useId();
  const ctrlRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // a11y #216 : associe le libellé au premier contrôle du champ (select, input…)
    const el = ctrlRef.current?.querySelector("select, input, textarea");
    if (el && !el.getAttribute("aria-label") && !el.getAttribute("aria-labelledby")) {
      el.setAttribute("aria-labelledby", labelId);
    }
  });
  return (
    <div className="set-row">
      <div className="set-main">
        <div className="set-label" id={labelId}>{label}</div>
        {desc && <div className="set-desc">{desc}</div>}
      </div>
      <div className="set-ctrl" ref={ctrlRef}>{children}</div>
    </div>
  );
}

/// Ligne de section façon Nova (#92) : icône + titre + chevron, le corps se déplie au clic.
/// En recherche (q non vide), `open` est forcé à true côté appelant.
export function SetGroup({ icon, title, badge, open, onToggle, children }: { icon: string; title: string; badge?: React.ReactNode; open: boolean; onToggle: () => void; children: React.ReactNode }) {
  return (
    <div className={`set-group ${open ? "open" : ""}`}>
      <button type="button" className="set-group-head" onClick={onToggle}>
        <span className="set-group-ico"><Icon name={icon} size={20} /></span>
        <span className="set-group-title">{title}</span>
        {badge && <span className="upd-badge">{badge}</span>}
        <Icon name="chevron" size={18} className="set-group-chev" />
      </button>
      {open && <div className="set-group-body">{children}</div>}
    </div>
  );
}

/// Depliable « Avancé » d'une carte de réglages (#215 — divulgation progressive,
/// principes Rozycka) : les réglages experts restent accessibles en 1 clic,
/// derrière un badge « expert » discret. `forceOpen` (recherche active) ouvre
/// toujours le contenu.
export function Advanced({ forceOpen, children }: { forceOpen?: boolean; children: React.ReactNode }) {
  const [open, setOpen] = useState(false);
  const shown = forceOpen === true || open;
  return (
    <div className={`adv ${shown ? "open" : ""}`}>
      <button type="button" className="adv-head" aria-expanded={shown} onClick={() => setOpen(!open)}>
        <span className="badge expert">{t("expert")}</span>
        <span className="adv-title">{t("Réglages avancés")}</span>
        <Icon name="chevron" size={16} className="set-group-chev" />
      </button>
      {shown && <div className="adv-body">{children}</div>}
    </div>
  );
}

/// Interfaces réseau : état + activer/désactiver (#44).
export function NetInterfaces({ say }: { say: (m: string) => void }) {
  const [ifs, setIfs] = useState<NetInterface[] | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(async () => {
    try { setIfs(await api.netInterfaces()); } catch (e) { say(e instanceof Error ? e.message : String(e)); }
  }, [say]);
  useEffect(() => { load(); }, [load]);
  const toggle = async (name: string, up: boolean) => {
    setBusy(true);
    try {
      setIfs(await api.netInterfaceAction(name, up ? "down" : "up"));
      say(up ? `${name} désactivée` : `${name} activée`);
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(false); }
  };
  if (!ifs) return <div className="empty">{t("Chargement…")}</div>;
  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 6, minWidth: 440 }}>
      {ifs.map((i) => (
        <div key={i.name} className="mr-peer" style={{ justifyContent: "space-between" }}>
          <div style={{ minWidth: 0 }}>
            <div className="mr-name">
              {i.name} {i.wifi && <span className="badge">Wi-Fi</span>} {i.loopback && <span className="badge">loopback</span>} {i.default_route && <span className="badge">{t("route par défaut")}</span>}
            </div>
            <div className="mr-base">{i.ips.join(", ") || t("pas d'adresse IP")}{i.mac ? ` · ${i.mac}` : ""}</div>
          </div>
          <div style={{ display: "flex", gap: 6, alignItems: "center", flex: "none" }}>
            <span className={`badge ${i.up ? "live" : ""}`}>{i.up ? t("active") : t("inactive")}</span>
            {!i.loopback && (
              <button className="btn ghost sm" disabled={busy} onClick={() => toggle(i.name, i.up)}>
                {i.up ? t("Désactiver") : t("Activer")}
              </button>
            )}
          </div>
        </div>
      ))}
      <button className="btn ghost sm" style={{ alignSelf: "flex-start" }} onClick={load} disabled={busy}>
        <Icon name="refresh" size={16} /> {t("Actualiser")}
      </button>
    </div>
  );
}

export function SettingsView({ settings, updateSettings, say, refresh, packs, system }: {
  settings: Settings | null;
  updateSettings: (patch: (s: Settings) => Settings, ok?: string) => Promise<void>;
  say: (m: string) => void;
  refresh: () => Promise<void>;
  packs: Packs | null;
  system: SystemInfo | null;
}) {
  // Champ de recherche des réglages : état LOCAL, indépendant de la topbar
  // (revue !500 : la requête de la topbar ne doit pas fuiter ici, et inversement).
  const [q, setQ] = useState("");
  // Section dépliée de la liste façon Nova (null = toutes repliées).
  const [openSec, setOpenSec] = useState<string | null>(t("Système")); // #461 : Système en haut, dépliée par défaut
  const [storage, setStorage] = useState<StorageInfo | null>(null);
  const [streamCache, setStreamCache] = useState<StreamCacheInfo | null>(null);
  const [streamCacheBusy, setStreamCacheBusy] = useState(false);
  const [logs, setLogs] = useState<string | null>(null);
  const [busy, setBusy] = useState("");
  const [shares, setShares] = useState<ShareLink[]>([]);
  const loadShares = useCallback(() => { api.listShares().then(setShares).catch(() => { }); }, []);
  useEffect(() => { loadShares(); }, [loadShares]);

  // Édition de packs communautaires (thème CSS / pack de langue) — #41.
  const [packKind, setPackKind] = useState<"theme" | "locale">("theme");
  const [packId, setPackId] = useState("");
  const [packBody, setPackBody] = useState("");
  const [packBusy, setPackBusy] = useState(false);
  const savePack = async () => {
    const id = packId.trim();
    if (!id || !packBody.trim() || packBusy) return;
    setPackBusy(true);
    try {
      if (packKind === "theme") await api.saveThemePack(id, packBody);
      else await api.saveLocalePack(id, packBody);
      say(t("Pack « {id} » enregistré", { id }));
      setPackId(""); setPackBody("");
      await refresh();
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setPackBusy(false); }
  };
  const delPack = async (kind: "theme" | "locale", id: string) => {
    try {
      if (kind === "theme") await api.deleteThemePack(id);
      else await api.deleteLocalePack(id);
      say(t("Pack « {id} » supprimé", { id }));
      await refresh();
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
  };

  // Statut DoP/WASAPI des périphériques (Windows uniquement).
  const [dop, setDop] = useState<DopStatus | null>(null);
  const [dopRate, setDopRate] = useState(176400);
  const [dopBusy, setDopBusy] = useState(false);
  const loadDop = useCallback(() => { api.dopStatus().then(setDop).catch(() => { }); }, []);
  useEffect(() => { loadDop(); }, [loadDop]);

  // Sauvegarde / restauration (#40)
  const [davBase, setDavBase] = useState("");
  const [davFile, setDavFile] = useState("");
  const [davUser, setDavUser] = useState("");
  const [davPass, setDavPass] = useState("");
  const fileRef = useRef<HTMLInputElement | null>(null);
  // jeton d'autorisation Last.fm en cours de validation (#26)
  const lfToken = useRef<string | null>(null);

  useEffect(() => {
    api.systemStorage().then(setStorage).catch(() => { });
  }, []);
  const loadStreamCache = useCallback(async () => {
    try { setStreamCache(await api.streamCache()); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
  }, [say]);
  useEffect(() => {
    loadStreamCache();
    const timer = window.setInterval(loadStreamCache, 5000);
    return () => window.clearInterval(timer);
  }, [loadStreamCache]);
  const clearStreamCache = async () => {
    if (!window.confirm(t("Vider le cache des flux Archive.org ? La piste en cours sera conservée."))) return;
    setStreamCacheBusy(true);
    try {
      setStreamCache(await api.clearStreamCache());
      say(t("Cache nettoyé"));
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setStreamCacheBusy(false); }
  };

  // Mise à jour Auris (#199) + binaire yt-dlp (#200).
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  // #309 : une install a réussi -> proposer « Redémarrer Auris »
  const [needsRestart, setNeedsRestart] = useState(false);
  // #496 : modale de mise à jour partagée (composant UpdateModal, « Avis de mise
  // à jour » façon Readest) — ouverte ici avec re-vérification GitHub.
  const [updOpen, setUpdOpen] = useState(false);
  const [ytdlp, setYtdlp] = useState<YtdlpStatus | null>(null);
  const loadUpdate = useCallback(() => { api.updateCheck().then(setUpdate).catch(() => { }); }, []);
  const loadYtdlp = useCallback(() => { api.ytdlpStatus().then(setYtdlp).catch(() => { }); }, []);
  useEffect(() => { loadUpdate(); loadYtdlp(); }, [loadUpdate, loadYtdlp]);

  // Catalogue de thèmes communautaire (#155).
  const [tc, setTc] = useState<ThemeCatalogResponse | null>(null);
  const [tcErr, setTcErr] = useState("");
  const [tcQ, setTcQ] = useState("");
  const [tcBusy, setTcBusy] = useState("");
  const [regUrl, setRegUrl] = useState("");
  const loadTc = useCallback((refresh = false) => {
    setTcErr("");
    api.themesCatalog(refresh).then(setTc).catch((e) => setTcErr(e instanceof Error ? e.message : String(e)));
  }, []);
  useEffect(() => { loadTc(); }, [loadTc]);
  useEffect(() => { if (settings) setRegUrl(settings.themes.registry_url); }, [settings?.themes.registry_url]);
  const applyRegistry = async () => {
    const url = regUrl.trim();
    if (!url || !settings) return;
    await updateSettings((s) => ({ ...s, themes: { ...s.themes, registry_url: url } }), t("Registre mis à jour"));
    loadTc(true);
  };
  const installTheme = async (id: string) => {
    if (tcBusy) return;
    setTcBusy(id);
    try {
      await api.themeInstallFromCatalog(id);
      say(t("Thème « {id} » installé et activé", { id }));
      await refresh();
      loadTc();
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setTcBusy(""); }
  };
  // Schéma de réglages du pack de thème actif (#155).
  const [schema, setSchema] = useState<ThemePackManifest | null>(null);
  useEffect(() => {
    setSchema(null);
    const th = settings?.appearance.theme;
    if (settings && th && !["dark", "light", "system"].includes(th)) {
      api.themeSchema(th).then(setSchema).catch(() => setSchema(null));
    }
  }, [settings?.appearance.theme]);
  const setThemeSetting = (key: string, v: string) =>
    updateSettings((s) => ({ ...s, appearance: { ...s.appearance, theme_settings: { ...(s.appearance.theme_settings ?? {}), [key]: v } } }));
  // Modules core (#155) : PUT /api/settings/modules dédié.
  const toggleModule = async (id: keyof ModulesSettings, on: boolean) => {
    if (!settings) return;
    const next = { ...settings.modules, [id]: on };
    try {
      const back = await api.settingsModules(next);
      await updateSettings((s) => ({ ...s, modules: back }));
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
  };

  if (!settings) return <div className="empty">{t("Chargement des réglages…")}</div>;

  const qn = q.trim().toLowerCase();
  const show = (label: string, desc?: string) =>
    !qn || label.toLowerCase().includes(qn) || (desc ?? "").toLowerCase().includes(qn);

  const setPlayback = <K extends keyof Settings["playback"]>(k: K, v: Settings["playback"][K]) =>
    updateSettings((s) => ({ ...s, playback: { ...s.playback, [k]: v } }));
  const setAppearance = <K extends keyof Settings["appearance"]>(k: K, v: Settings["appearance"][K]) =>
    updateSettings((s) => ({ ...s, appearance: { ...s.appearance, [k]: v } }));
  const setSystem = <K extends keyof Settings["system"]>(k: K, v: Settings["system"][K]) =>
    updateSettings((s) => ({ ...s, system: { ...s.system, [k]: v } }));
  const setNetwork = <K extends keyof Settings["network"]>(k: K, v: Settings["network"][K]) =>
    updateSettings((s) => ({ ...s, network: { ...s.network, [k]: v } }));
  const setSources = <K extends keyof Settings["sources"]>(k: K, v: Settings["sources"][K]) =>
    updateSettings((s) => ({ ...s, sources: { ...s.sources, [k]: v } }));
  const setLastfm = <K extends keyof Settings["lastfm"]>(k: K, v: Settings["lastfm"][K]) =>
    updateSettings((s) => ({ ...s, lastfm: { ...s.lastfm, [k]: v } }));
  const setLb = <K extends keyof Settings["listenbrainz"]>(k: K, v: Settings["listenbrainz"][K]) =>
    updateSettings((s) => ({ ...s, listenbrainz: { ...s.listenbrainz, [k]: v } }));
  const setDiscord = <K extends keyof Settings["discord"]>(k: K, v: Settings["discord"][K]) =>
    updateSettings((s) => ({ ...s, discord: { ...s.discord, [k]: v } }));
  const setMb = <K extends keyof Settings["musicbrainz"]>(k: K, v: Settings["musicbrainz"][K]) =>
    updateSettings((s) => ({ ...s, musicbrainz: { ...s.musicbrainz, [k]: v } }));

  const power = async (fn: () => Promise<unknown>, label: string) => {
    setBusy(label);
    try { await fn(); say(`${label} demandé`); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  const reset = async () => {
    if (!window.confirm("Reset usine : bibliothèque, playlists, sources et réglages seront remis à zéro. Continuer ?")) return;
    setBusy("reset");
    try {
      await api.systemReset();
      say("Reset effectué — redémarrage recommandé");
      await refresh();
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  // #309 : sélecteur de canal stable/nightly + redémarrage après install.
  const setChannel = async (ch: string) => {
    setBusy("update-channel");
    try {
      await api.updateSetChannel(ch);
      setNeedsRestart(false);
      setUpdate(null);
      await loadUpdate();
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };
  const restartAuris = async () => {
    setBusy("update-restart");
    try {
      const r = await api.updateRestart();
      say(r.message ?? (r.ok ? t("Auris redémarré") : t("Redémarrage impossible")));
      if (r.ok) setNeedsRestart(false);
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  // Installation du binaire yt-dlp (#200).
  const installYtdlp = async () => {
    setBusy("ytdlp");
    try {
      const r = await api.ytdlpInstall();
      if (r.installed) say(t("yt-dlp {v} installé dans {p}", { v: r.version ?? r.release ?? "?", p: r.path ?? "" }));
      else say(r.error ?? t("Installation de yt-dlp échouée"));
      loadYtdlp();
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  const downloadBackup = async () => {
    setBusy("backup");
    try {
      const blob = await api.backup();
      const a = document.createElement("a");
      a.href = URL.createObjectURL(blob);
      a.download = `auris-backup-${new Date().toISOString().replace(/[:T]/g, "-").slice(0, 19)}.zip`;
      a.click();
      URL.revokeObjectURL(a.href);
      say("Sauvegarde téléchargée");
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  const restoreFile = async (f: File) => {
    if (!window.confirm(`Restaurer la sauvegarde « ${f.name} » ? Réglages, favoris, playlists, historique et partages actuels seront remplacés.`)) return;
    setBusy("restore");
    try {
      const r = await api.restore(f);
      say(`Sauvegarde restaurée (${r.files} fichiers)`);
      setTimeout(() => window.location.reload(), 800);
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  const pushWebdav = async () => {
    setBusy("dav-push");
    try {
      const r = await api.backupWebdav({ url: davBase.trim(), user: davUser.trim() || undefined, password: davPass || undefined }); // ggignore — champ de formulaire, pas un secret
      say(`Sauvegarde envoyée : ${r.pushed} (${fmtBytes(r.bytes)})`);
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  const restoreWebdav = async () => {
    if (!window.confirm("Restaurer la sauvegarde depuis WebDAV ? Les données actuelles seront remplacées.")) return;
    setBusy("dav-restore");
    try {
      const r = await api.restoreWebdav({ url: davFile.trim(), user: davUser.trim() || undefined, password: davPass || undefined }); // ggignore — champ de formulaire, pas un secret
      say(`Sauvegarde restaurée depuis WebDAV (${r.files} fichiers)`);
      setTimeout(() => window.location.reload(), 800);
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  const p = settings.playback, ap = settings.appearance, sy = settings.system, nw = settings.network, so = settings.sources;
  // #155 : theme_settings peut manquer d'un PUT partiel — jamais undefined ici
  const ts = ap.theme_settings ?? {};
  const lf = settings.lastfm, lb = settings.listenbrainz, dc = settings.discord, mb = settings.musicbrainz;

  // #215 — les réglages experts de la carte Lecture (rééchantillonnage, mode
  // DSD/DoP) sont regroupés derrière le dépliable « Avancé ».
  const advPlayback = [
    show("Rééchantillonnage", "Autoriser la conversion de fréquence d'échantillonnage") && (
      <SetRow key="resampling" label="Rééchantillonnage" desc="Désactivé = bit-perfect, aucun resample (recommandé)">
        <Switch checked={p.resampling} label="rééchantillonnage" onChange={(v) => setPlayback("resampling", v)} />
      </SetRow>
    ),
    show("Lecture DSD", "DoP vers un DAC compatible, ou conversion en PCM") && (
      <SetRow key="dsd" label="Lecture DSD (DSF/DFF)" desc="DoP vers un DAC compatible, ou conversion en PCM haute fréquence">
        <select value={p.dsd_mode} onChange={(e) => setPlayback("dsd_mode", e.target.value as Settings["playback"]["dsd_mode"])}>
          <option value="dop">DSD over PCM (DoP)</option>
          <option value="pcm">Converti en PCM</option>
        </select>
      </SetRow>
    ),
  ].filter(Boolean) as React.ReactNode[];

  const sections: { icon: string; title: string; badge?: React.ReactNode; rows: React.ReactNode[] }[] = [
    {
      icon: "gear",
      title: t("Système"),
      badge: update?.update_available ? t("v{latest} disponible", { latest: update.latest_version }) : undefined,
      rows: [
        // #418 : une seule ligne « Mise à jour » — version installée + statut de
        // vérification + canal + bouton principal « Mettre à jour » (ouvre la modale).
        show("Mise à jour", "Version installée et dernière version disponible — vérifier et installer") && (
          <SetRow key="update" label="Mise à jour"
            desc={`${system ? `v${system.version} · ${system.git} · compilé le ${system.build_time}` : "chargement…"} — ${update
                ? update.error
                  ? t("Vérification impossible : {err}", { err: update.error })
                  : `${update.update_available
                    ? `v${update.latest_version || "?"} disponible (installée : v${update.current_version || "?"})`
                    : `À jour — v${update.current_version || "?"} (dernière : v${update.latest_version || "?"})`} · canal ${update.channel ?? "stable"}`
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
          <SetRow key="token" label="Token d'accès" desc="Si renseigné, un login est demandé à l'ouverture (session 30 jours). Laisser « ******** » = inchangé ; « Retirer » = suppression.">
            <input type="password" value={sy.access_token ?? ""} placeholder={t("aucun token")} style={{ width: 220 }} autoComplete="new-password"
              onChange={(e) => setSystem("access_token", e.target.value.trim() === "" ? (sy.access_token ? "********" : null) : e.target.value)} />
            {sy.access_token && (
              <button className="btn ghost sm" onClick={() => setSystem("access_token", "")}>{t("Retirer")}</button>
            )}
          </SetRow>
        ),
        show("Se déconnecter", "Ferme la session courante (token d'accès)") && sy.access_token && (
          <SetRow key="logout" label="Session" desc="Ferme la session de connexion courante">
            <button className="btn ghost sm" onClick={async () => { try { await api.authLogout(); } catch { /* ignore */ } location.reload(); }}>{t("Se déconnecter")}</button>
          </SetRow>
        ),
        show("Stockage", "Espace utilisé par les données Auris") && (
          <SetRow key="storage" label="Stockage" desc={storage ? `${fmtBytes(storage.used_bytes)} utilisés sur ${fmtBytes(storage.total_bytes)} (libre ${fmtBytes(storage.free_bytes)}) — ${storage.data_dir}` : "chargement…"}>
            <button className="btn ghost sm" onClick={() => api.systemStorage().then(setStorage).catch((e) => say(String(e)))}><Icon name="refresh" size={16} /> Actualiser</button>
          </SetRow>
        ),
        show("Journaux", "Dernières lignes du journal Auris") && (
          <SetRow key="logs" label="Journaux" desc="400 dernières lignes du fichier de logs">
            <button className="btn ghost sm" onClick={async () => { try { setLogs(await api.systemLogs()); } catch (e) { say(e instanceof Error ? e.message : String(e)); } }}><Icon name="list" size={16} /> Voir les logs</button>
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
    },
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
                .catch((e) => say(e instanceof Error ? e.message : String(e)))}>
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
          <Advanced key="adv-playback" forceOpen={qn !== ""}>{advPlayback}</Advanced>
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
    {
      icon: "palette",
      title: t("Apparence"),
      rows: [
        show(t("Thème"), t("Thème de l'interface (packs embarqués ou déposés dans <data-dir>/themes)")) && (
          <SetRow key="theme" label={t("Thème")} desc={t("Thème de l'interface (packs embarqués ou déposés dans <data-dir>/themes)")}>
            <ThemeCards value={ap.theme} packs={packs?.themes ?? []} onChange={(v) => setAppearance("theme", v)} />
          </SetRow>
        ),
        schema && schema.settings.length > 0 && show(t("Réglages du thème"), t("Réglages spécifiques déclarés par le pack du thème actif")) && (
          <SetRow key="theme-settings" label={t("Réglages du thème")} desc={t("Réglages spécifiques déclarés par le pack du thème actif")}>
            <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
              {schema.settings.map((st) => (
                <label key={st.key} style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <span style={{ minWidth: 110 }}>{t(st.label)}</span>
                  {st.type === "color" && (
                    <input type="color" value={themeSettingValue(st, ts)}
                      onChange={(e) => setThemeSetting(st.key, e.target.value)} />
                  )}
                  {st.type === "bool" && (
                    <Switch checked={themeSettingValue(st, ts) === "true"} label={t(st.label)}
                      onChange={(v) => setThemeSetting(st.key, String(v))} />
                  )}
                  {st.type === "select" && (
                    <select value={themeSettingValue(st, ts)} onChange={(e) => setThemeSetting(st.key, e.target.value)}>
                      {(st.options ?? []).map((o) => <option key={o} value={o}>{o}</option>)}
                    </select>
                  )}
                  {st.type !== "color" && st.type !== "bool" && st.type !== "select" && (
                    <input type="text" value={themeSettingValue(st, ts)}
                      onChange={(e) => setThemeSetting(st.key, e.target.value)} />
                  )}
                </label>
              ))}
            </div>
          </SetRow>
        ),
        show(t("Langue"), t("Langue de l'interface (packs embarqués ou déposés dans <data-dir>/locales)")) && (
          <SetRow key="language" label={t("Langue")} desc={t("Langue de l'interface (packs embarqués ou déposés dans <data-dir>/locales)")}>
            <select value={ap.language} onChange={(e) => setAppearance("language", e.target.value)}>
              {(packs?.locales ?? []).map((lo) => (
                <option key={lo.id} value={lo.id}>{t(lo.name)}</option>
              ))}
              {!packs?.locales.some((lo) => lo.id === ap.language) && (
                <option value={ap.language}>{ap.language}</option>
              )}
            </select>
          </SetRow>
        ),
        show(t("Couleur d'accent"), "Couleur principale de l'interface — presets ou #RRGGBB") && (
          <SetRow key="accent" label={t("Couleur d'accent")} desc={t("Couleur principale de l'interface — presets ou #RRGGBB")}>
            <div className="range-ctrl">
              <div className="swatches">
                {ACCENT_PRESETS.map((c) => (
                  <button key={c} type="button" className={`swatch ${ap.accent.toLowerCase() === c ? "active" : ""}`}
                    style={{ background: c }} title={c} aria-label={`${t("Couleur d'accent")} ${c}`}
                    onClick={() => setAppearance("accent", c)} />
                ))}
              </div>
              <input type="color" value={ap.accent} aria-label="Couleur d'accent"
                onChange={(e) => setAppearance("accent", e.target.value)} style={{ width: 44, height: 32, padding: 2, border: "1px solid var(--border)", borderRadius: 6, background: "none" }} />
              <input type="text" value={ap.accent} style={{ width: 90 }}
                onChange={(e) => setAppearance("accent", e.target.value)} onBlur={() => setAppearance("accent", ap.accent)} />
            </div>
          </SetRow>
        ),
        show(t("Arrière-plan"), t("Arrière-plan de l'interface : aucun, pochette courante en glow, ou image personnalisée")) && (
          <SetRow key="bg" label={t("Arrière-plan")} desc={t("Arrière-plan de l'interface : aucun, pochette courante en glow, ou image personnalisée")}>
            <BackgroundCards value={ap.background ?? null} onChange={(v) => setAppearance("background", v ? v.trim() || null : null)} />
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "accessibility",
      title: t("Accessibilité"),
      rows: [
        show(t("Taille du texte"), t("Taille du texte de l'interface, de Petit à Plus grand — appliquée via la variable CSS --text-scale sur <html>")) && (
          <SetRow key="text-scale" label={t("Taille du texte")}
            desc={t("Taille du texte de l'interface, de Petit à Plus grand — appliquée via la variable CSS --text-scale sur <html>")}>
            <select value={ap.text_scale || "default"}
              onChange={(e) => setAppearance("text_scale", e.target.value)}>
              {TEXT_SCALE_LEVELS.map((lvl) => (
                <option key={lvl} value={lvl}>{t(TEXT_SCALE_LABELS[lvl])}</option>
              ))}
            </select>
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "grid",
      title: t("Modules"),
      rows: CORE_MODULES.map((m) =>
        show(t(m.label), t(m.desc)) && (
          <SetRow key={m.id} label={t(m.label)} desc={t(m.desc)}>
            <Switch checked={settings.modules[m.id]} label={t(m.label)} onChange={(v) => toggleModule(m.id, v)} />
          </SetRow>
        ),
      ).filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "puzzle",
      title: t("Packs communautaires"),
      rows: ([
        <SetRow key="pack-upload" label={t("Déposer un fichier")} desc={t("Fichier .css (thème) ou .json (langue) — son contenu est chargé dans l'éditeur ci-dessous")}>
          <input type="file" accept=".css,.json" onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = "";
            if (!f) return;
            const isCss = f.name.toLowerCase().endsWith(".css");
            setPackKind(isCss ? "theme" : "locale");
            setPackId(f.name.replace(/\.(css|json)$/i, ""));
            f.text().then(setPackBody).catch((err) => say(String(err)));
          }} />
        </SetRow>,
        <SetRow key="pack-edit" label={t("Nouveau pack")} desc={t("Thème CSS ou pack de langue JSON — utilisable ensuite dans la section Apparence ci-dessus")}>
          <div className="seg" style={{ marginRight: 8 }}>
            <button className={`seg-btn ${packKind === "theme" ? "active" : ""}`} onClick={() => setPackKind("theme")}>{t("Thème CSS")}</button>
            <button className={`seg-btn ${packKind === "locale" ? "active" : ""}`} onClick={() => setPackKind("locale")}>{t("Langue JSON")}</button>
          </div>
          <input type="text" value={packId} placeholder={packKind === "theme" ? "mon-theme" : "pt-BR"} style={{ width: 120 }}
            onChange={(e) => setPackId(e.target.value)} />
        </SetRow>,
        <div key="pack-body" style={{ margin: "-6px 4px 10px" }}>
          <textarea value={packBody} rows={6} style={{ width: "100%", fontFamily: "monospace", fontSize: 12 }}
            placeholder={packKind === "theme"
              ? t("/* variables CSS : --accent, --bg, --panel, --text… */")
              : t('{ "Clé française": "traduction" }')}
            onChange={(e) => setPackBody(e.target.value)} />
          <button className="btn sm" disabled={packBusy || !packId.trim() || !packBody.trim()} onClick={savePack}>
            <Icon name="download" size={14} /> {packBusy ? t("Enregistrement…") : t("Enregistrer le pack")}
          </button>
        </div>,
        <div key="pack-themes" style={{ margin: "4px 0 10px" }}>
          <div className="sources-label">{t("Thèmes")}</div>
          {(packs?.themes ?? []).map((th) => (
            <div key={th.id} className="src-card">
              <span className="src-ico"><Icon name="palette" size={22} /></span>
              <span className="src-main">
                <span className="src-name">{t(th.name)} <span className="badge">{th.builtin ? t("intégré") : t("communautaire")}</span>{ap.theme === th.id && <span className="badge ok">actif</span>}</span>
                <span className="src-sum">{th.id}{th.builtin ? "" : ` — <data-dir>/themes/${th.id}.css`}</span>
              </span>
              {ap.theme !== th.id && <button className="btn ghost sm" onClick={() => setAppearance("theme", th.id)}>{t("Activer")}</button>}
              {!th.builtin && (
                <button className="icon-btn" title={t("Modifier")} onClick={async () => {
                  setPackKind("theme"); setPackId(th.id);
                  try { setPackBody(await api.packThemeCss(th.id)); } catch (e) { say(String(e)); }
                }}><Icon name="edit" size={16} /></button>
              )}
              {!th.builtin && (
                <button className="icon-btn danger" title={t("Supprimer")} onClick={() => delPack("theme", th.id)}><Icon name="trash" size={16} /></button>
              )}
            </div>
          ))}
        </div>,
        <div key="pack-locales" style={{ margin: "4px 0 10px" }}>
          <div className="sources-label">{t("Langues")}</div>
          {(packs?.locales ?? []).map((lo) => (
            <div key={lo.id} className="src-card">
              <span className="src-ico"><Icon name="globe" size={22} /></span>
              <span className="src-main">
                <span className="src-name">{t(lo.name)} <span className="badge">{lo.builtin ? t("intégré") : t("communautaire")}</span>{ap.language === lo.id && <span className="badge ok">active</span>}</span>
                <span className="src-sum">{lo.id}{lo.builtin ? "" : ` — <data-dir>/locales/${lo.id}.json`}</span>
              </span>
              {ap.language !== lo.id && <button className="btn ghost sm" onClick={() => setAppearance("language", lo.id)}>{t("Activer")}</button>}
              {!lo.builtin && (
                <button className="icon-btn" title={t("Modifier")} onClick={async () => {
                  setPackKind("locale"); setPackId(lo.id);
                  try { setPackBody(await api.packLocaleJson(lo.id)); } catch (e) { say(String(e)); }
                }}><Icon name="edit" size={16} /></button>
              )}
              {!lo.builtin && (
                <button className="icon-btn danger" title={t("Supprimer")} onClick={() => delPack("locale", lo.id)}><Icon name="trash" size={16} /></button>
              )}
            </div>
          ))}
        </div>,
      ] as React.ReactNode[]),
    },
    {
      icon: "star",
      title: t("Catalogue de thèmes"),
      rows: [
        show(t("Registre de thèmes"), t("URL du registre index.json des thèmes communautaires")) && (
          <SetRow key="tc-reg" label={t("Registre de thèmes")} desc={t("URL du registre index.json des thèmes communautaires")}>
            <input type="text" value={regUrl} style={{ width: 280 }} placeholder="https://…/index.json"
              onChange={(e) => setRegUrl(e.target.value)} />
            <button className="btn sm" onClick={applyRegistry}>{t("Appliquer")}</button>
          </SetRow>
        ),
        show(t("Rechercher dans le catalogue…"), t("Filtrer les thèmes du registre")) && (
          <SetRow key="tc-q" label={t("Rechercher dans le catalogue…")} desc={t("Filtrer les thèmes du registre")}>
            <input type="text" value={tcQ} placeholder={t("Rechercher dans le catalogue…")}
              onChange={(e) => setTcQ(e.target.value)} />
          </SetRow>
        ),
        tcErr && (
          <div key="tc-err" style={{ margin: "4px 4px 10px", color: "var(--danger, #e22134)" }}>
            {t("Catalogue indisponible : {e}", { e: tcErr })}
          </div>
        ),
        !tcErr && filterThemes(tc?.themes ?? [], tcQ).length === 0 && (
          <div key="tc-empty" className="empty" style={{ padding: 12 }}>{t("Le catalogue est vide.")}</div>
        ),
        ...filterThemes(tc?.themes ?? [], tcQ).map((th) => {
          const installed = (packs?.themes ?? []).find((pp) => pp.id === th.id);
          const active = ap.theme === th.id;
          return (
            <div key={th.id} className="src-card">
              {th.preview_url && (
                <img src={th.preview_url} alt={th.name}
                  style={{ width: 72, height: 44, objectFit: "cover", borderRadius: 6, border: "1px solid var(--border)" }} />
              )}
              <span className="src-main">
                <span className="src-name">{th.name} <span className="badge">v{th.version}</span>
                  {active && <span className="badge ok">{t("actif")}</span>}
                  {installed && !active && <span className="badge">{t("Installé")}</span>}
                </span>
                <span className="src-sum">
                  {th.description ?? th.id}{th.authors.length > 0 ? ` — ${th.authors.join(", ")}` : ""}{th.license ? ` · ${th.license}` : ""}
                </span>
              </span>
              {installed
                ? !active && <button className="btn ghost sm" onClick={() => setAppearance("theme", th.id)}>{t("Activer")}</button>
                : (
                  <button className="btn sm" disabled={tcBusy === th.id} onClick={() => installTheme(th.id)}>
                    {tcBusy === th.id ? t("Installation…") : t("Installer")}
                  </button>
                )}
            </div>
          );
        }),
        tc && (
          <div key="tc-meta" className="dim" style={{ margin: "2px 4px 10px", fontSize: 12 }}>
            {tc.cached ? t("Catalogue en cache local…") : t("Catalogue du registre : {url}", { url: tc.registry_url })}
          </div>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "download",
      title: t("Sauvegarde"),
      rows: [
        show("Télécharger la sauvegarde", "ZIP : réglages, favoris, épingles, playlists, historique et partages") && (
          <SetRow key="dl" label="Télécharger la sauvegarde (ZIP)" desc="Réglages + données utilisateur. La bibliothèque n'est pas incluse : elle est reconstruite par un scan.">
            <button className="btn ghost sm" disabled={busy === "backup"} onClick={downloadBackup}>
              <Icon name="download" size={16} /> {busy === "backup" ? "…" : "Télécharger (.zip)"}
            </button>
          </SetRow>
        ),
        show("Restaurer une sauvegarde", "Depuis un fichier ZIP précédemment téléchargé") && (
          <SetRow key="restore" label="Restaurer une sauvegarde" desc="Remplace réglages, favoris, épingles, playlists, historique et partages — l'interface se recharge ensuite">
            <input ref={fileRef} type="file" accept=".zip,application/zip" style={{ display: "none" }}
              onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ""; if (f) void restoreFile(f); }} />
            <button className="btn ghost sm" disabled={busy === "restore"} onClick={() => fileRef.current?.click()}>
              <Icon name="eject" size={16} /> {busy === "restore" ? "…" : "Choisir un .zip…"}
            </button>
          </SetRow>
        ),
        show("WebDAV", "Envoyer ou restaurer la sauvegarde sur un serveur WebDAV (Nextcloud, NAS…)") && (
          <SetRow key="webdav" label="Sauvegarde WebDAV" desc="Envoi : URL du dossier. Restauration : URL complète du fichier .zip. Identifiants facultatifs.">
            <div style={{ display: "flex", flexDirection: "column", gap: 6, alignItems: "flex-end" }}>
              <input type="text" value={davBase} placeholder="https://nas/dav/auris/ (envoi)" style={{ width: 330 }}
                onChange={(e) => setDavBase(e.target.value)} />
              <input type="text" value={davFile} placeholder="https://nas/dav/auris/backup.zip (restauration)" style={{ width: 330 }}
                onChange={(e) => setDavFile(e.target.value)} />
              <div style={{ display: "flex", gap: 6 }}>
                <input type="text" value={davUser} placeholder="utilisateur" style={{ width: 120 }} onChange={(e) => setDavUser(e.target.value)} />
                <input type="password" value={davPass} placeholder="mot de passe" style={{ width: 140 }} onChange={(e) => setDavPass(e.target.value)} />
              </div>
              <div style={{ display: "flex", gap: 6 }}>
                <button className="btn ghost sm" disabled={busy === "dav-push" || !davBase.trim()} onClick={pushWebdav}>
                  <Icon name="server" size={16} /> {busy === "dav-push" ? "…" : "Envoyer"}
                </button>
                <button className="btn ghost sm" disabled={busy === "dav-restore" || !davFile.trim()} onClick={restoreWebdav}>
                  {busy === "dav-restore" ? "…" : "Restaurer"}
                </button>
              </div>
            </div>
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "star",
      title: t("Last.fm / MusicBrainz"),
      rows: [
        show("Last.fm", "Scrobble automatique et « en cours de lecture » vers Last.fm") && (
          <SetRow key="lf-on" label="Last.fm" desc="Scrobble quand la piste dépasse 50 % de sa durée (ou 4 min, min 30 s) + « en cours de lecture »">
            <Switch checked={lf.enabled} label="Last.fm" onChange={(v) => setLastfm("enabled", v)} />
          </SetRow>
        ),
        show("Clés API Last.fm", "api_key + shared_secret du compte API Last.fm") && (
          <SetRow key="lf-key" label="Clés API Last.fm" desc="Créer un compte API sur last.fm/api/account/create (32 caractères hex)">
            <div style={{ display: "flex", flexDirection: "column", gap: 6, alignItems: "flex-end" }}>
              <input type="text" value={lf.api_key} placeholder="api_key (32 hex)" style={{ width: 310 }}
                onChange={(e) => setLastfm("api_key", e.target.value.trim())} />
              <input type="password" value={lf.shared_secret} placeholder="shared_secret" style={{ width: 310 }}
                onChange={(e) => setLastfm("shared_secret", e.target.value)} />
            </div>
          </SetRow>
        ),
        show("Session Last.fm", "Autorisation du compte (flux token → navigateur → session)") && (
          <SetRow key="lf-auth" label="Session Last.fm" desc={lf.session_key ? "Session enregistrée" : "Aucune session enregistrée"}>
            <div style={{ display: "flex", gap: 6, flexWrap: "wrap", justifyContent: "flex-end" }}>
              <button className="btn ghost sm" disabled={!lf.api_key || !lf.shared_secret} onClick={async () => {
                try {
                  const r = await api.lastfmToken();
                  lfToken.current = r.token;
                  window.open(r.auth_url, "_blank", "noopener");
                  say("Autorisez Auris sur Last.fm dans l'onglet ouvert, puis cliquez sur « Finaliser »");
                } catch (e) { say(e instanceof Error ? e.message : String(e)); }
              }}>1. Autoriser…</button>
              <button className="btn ghost sm" disabled={!lfToken.current} onClick={async () => {
                try {
                  const r = await api.lastfmSession(lfToken.current!);
                  lfToken.current = null;
                  await setLastfm("session_key", r.session_key);
                  say(`Session enregistrée pour ${r.name}`);
                } catch (e) { say(e instanceof Error ? e.message : String(e)); }
              }}>2. Finaliser la session</button>
              <button className="btn ghost sm" disabled={!lf.session_key} onClick={async () => {
                try {
                  const r = await api.lastfmTest();
                  say(`Last.fm connecté : ${r.name ?? "?"} (${r.playcount ?? 0} écoutes)`);
                } catch (e) { say(e instanceof Error ? e.message : String(e)); }
              }}>Tester</button>
            </div>
          </SetRow>
        ),
        show("MusicBrainz", "Fiche recording (sortie, label, tags, ISRC, note) dans l'onglet Infos") && (
          <SetRow key="mb" label="MusicBrainz" desc="API publique WS2 (1 req/s, cache 10 min) — enrichit l'onglet Infos de la lecture en cours">
            <Switch checked={mb.enabled} label="MusicBrainz" onChange={(v) => setMb("enabled", v)} />
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "wave",
      title: t("ListenBrainz"),
      rows: [
        show("ListenBrainz", "Scrobble automatique vers ListenBrainz (serveur public ou auto-hébergé)") && (
          <SetRow key="lb-on" label="ListenBrainz" desc="Chaque morceau écouté au-delà du seuil (50 % ou 4 min) est envoyé à ListenBrainz (#108)">
            <Switch checked={lb.enabled} label="ListenBrainz" onChange={(v) => setLb("enabled", v)} />
          </SetRow>
        ),
        show("Token ListenBrainz", "User token du compte (listenbrainz.org/settings ou instance perso)") && (
          <SetRow key="lb-token" label="Token ListenBrainz" desc="User token du compte — visible sur la page des réglages de votre instance ListenBrainz">
            <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
              <input type="password" value={lb.user_token} placeholder="user token" style={{ width: 260 }}
                onChange={(e) => setLb("user_token", e.target.value.trim())} />
              <button className="btn ghost sm" disabled={!lb.user_token} onClick={async () => {
                try {
                  const r = await api.listenbrainzTest();
                  say(`ListenBrainz connecté : ${r.user ?? "?"}`);
                } catch (e) { say(e instanceof Error ? e.message : String(e)); }
              }}>Tester</button>
            </div>
          </SetRow>
        ),
        show("URL ListenBrainz", "Instance auto-hébergée (défaut : api.listenbrainz.org)") && (
          <SetRow key="lb-url" label="URL ListenBrainz" desc="Laisser vide pour le serveur public ; ex. https://lb.mondomaine.tld pour une instance perso">
            <input type="text" value={lb.base_url ?? ""} placeholder="https://api.listenbrainz.org" style={{ width: 260 }}
              onChange={(e) => setLb("base_url", e.target.value.trim() || null)} />
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "share",
      title: t("Discord"),
      rows: [
        show("Discord Rich Presence", "Affiche la lecture en cours sur votre profil Discord") && (
          <SetRow key="dc-on" label="Rich Presence" desc="La piste en cours apparaît sur votre profil Discord (« écoute Auris ») — via l'IPC local, aucune donnée ne transite par nos serveurs (#115)">
            <Switch checked={dc.enabled} label="Rich Presence" onChange={(v) => setDiscord("enabled", v)} />
          </SetRow>
        ),
        show("Application Discord", "Client ID de l'application Discord (discord.com/developers/applications)") && (
          <SetRow key="dc-id" label="Application Discord" desc="Créez une app sur discord.com/developers/applications et collez son Application ID (18-20 chiffres)">
            <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
              <input type="text" value={dc.client_id} placeholder="client_id (18-20 chiffres)" style={{ width: 260 }}
                onChange={(e) => setDiscord("client_id", e.target.value.trim())} />
              <button className="btn ghost sm" disabled={!dc.client_id} onClick={async () => {
                try {
                  const r = await api.discordTest();
                  say(r.detail ?? "Discord détecté");
                } catch (e) { say(e instanceof Error ? e.message : String(e)); }
              }}>Tester</button>
            </div>
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "wifi",
      title: t("Réseau"),
      rows: [
        show("Nom d'hôte", "Nom d'hôte souhaité pour la machine (Linux uniquement)") && (
          <SetRow key="hostname" label="Nom d'hôte" desc="Appliqué au mieux selon l'OS (Linux uniquement)">
            <input type="text" value={nw.hostname ?? ""} placeholder="auris.local" style={{ width: 220 }}
              onChange={(e) => setNetwork("hostname", e.target.value.trim() || null)} />
          </SetRow>
        ),
        show("Enceinte DLNA", "MediaRenderer UPnP AVTransport BubbleUPnP Hi-Fi Cast diffuser") && (
          <SetRow key="dlna" label="Enceinte DLNA" desc="Auris apparaît comme enceinte DLNA (AVTransport + volume) dans BubbleUPnP, Hi-Fi Cast… pour recevoir de la musique poussée depuis un autre appareil">
            <Switch checked={nw.dlna_renderer} label="DLNA" onChange={(v) => setNetwork("dlna_renderer", v)} />
          </SetRow>
        ),
        show("Interfaces réseau", "État Ethernet/Wi-Fi, route par défaut, activer/désactiver") && (
          <SetRow key="netif" label="Interfaces réseau" desc="État des interfaces (Ethernet + Wi-Fi peuvent être actives en même temps) — activer/désactiver exige les droits root/administrateur">
            <NetInterfaces say={say} />
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "folder",
      title: t("Sources"),
      rows: [
        show("Découverte de métadonnées musicales", "Tags et pochettes extraits à l'indexation") && (
          <SetRow key="metadata" label="Découverte de métadonnées musicales" desc="Extraction des tags et pochettes lors du scan">
            <Switch checked={so.metadata_discovery} label="métadonnées" onChange={(v) => setSources("metadata_discovery", v)} />
          </SetRow>
        ),
        <SetRow key="health" label={t("Vérification périodique des sources")} desc={t("Sonde de santé toutes les 30 min (latence + lecture d'un extrait), pastille dans la page Sources")}>
          <Switch checked={so.health_check} label={t("Vérification périodique des sources")} onChange={(v) => setSources("health_check", v)} />
        </SetRow>,
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "share",
      title: t("Partage"),
      rows: [
        show("Liens de partage", "URL publiques /share/<token> pour écouter une piste, un album ou une playlist depuis un autre appareil") && (
          <SetRow key="shares" label="Liens de partage" desc={shares.length ? `${shares.length} lien(s) actif(s)` : "aucun lien actif"}>
            <button className="btn ghost sm" onClick={loadShares}><Icon name="refresh" size={16} /> Actualiser</button>
          </SetRow>
        ),
        show("API Subsonic", "Serveur compatible Subsonic (lecture seule) pour clients tiers : DSub, Ultrasonic, Strawberry…") && (
          <SetRow key="subsonic" label="API Subsonic" desc="Serveur compatible Subsonic (lecture seule) pour clients tiers : DSub, Ultrasonic, Strawberry…">
            <code>{window.location.origin}/rest</code>
          </SetRow>
        ),
        show("Serveur MPD", "Protocole MPD sur port 6600 pour clients tiers : Cantata, Mpdroid, MALP, mconnectHD…") && (
          <SetRow key="mpd" label="Serveur MPD" desc="Protocole MPD (Music Player Daemon) pour clients tiers : Cantata, Mpdroid, MALP, mconnectHD…">
            <code>{window.location.hostname}:6600</code>
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
  ].map((sec) => ({ ...sec, rows: sec.rows.filter(Boolean) }));

  const visible = sections.filter((s) => s.rows.length > 0);

  return (
    <div className="settings">
      {/* #473 : la recherche des réglages a son propre champ (plus de barre topbar ici). */}
      <div className="input-wrap settings-search">
        <Icon name="search" size={16} />
        <input type="text" aria-label={t("Rechercher dans les réglages…")} placeholder={t("Rechercher dans les réglages…")} value={q} onChange={(e) => setQ(e.target.value)} />
      </div>
      {visible.length === 0 && <div className="empty">{t("Aucun réglage ne correspond à « {q} ».", { q })}</div>}
      {visible.map((sec) => (
        <SetGroup key={sec.title} icon={sec.icon} title={sec.title} badge={sec.badge}
          open={qn ? true : openSec === sec.title}
          onToggle={() => setOpenSec(openSec === sec.title ? null : sec.title)}>
          {sec.rows}
        </SetGroup>
      ))}
      {show("DoP", "Régler le DAC pour la lecture DSD (fichiers .dsf) en DoP") && dop?.windows && (
        <SetGroup icon="chip" title="DoP — DAC USB (Windows)" open={qn !== "" || openSec === "dop"} onToggle={() => setOpenSec(openSec === "dop" ? null : "dop")}>
          <section className="set-card">
            <h2>DoP — lecture DSD sur DAC USB (Windows)</h2>
            {(() => {
              const devName = dop.current_device;
              const dev = dop.devices.find((d) => devName != null && sameDevice(d.name, devName)) ?? dop.devices[0] ?? null;
              const mix = dev?.mix ?? null;
              const def = dev?.default_format ?? null;
              // « Prêt » = mode exclusif actif (mixeur contourné), ou Default Format
              // (adopté au prochain rebranchement) en PCM entier à la porteuse.
              const ok = dop.exclusive_enabled || (def != null && !def.is_float && def.rate === dopRate);
              return (
                <>
                  <SetRow label="État WASAPI du DAC"
                    desc={dev ? `${dev.name} — mix actuel : ${fmtMix(mix)} ; format adopté au prochain rebranchement : ${fmtMix(def)}` : "Aucun périphérique audio détecté"}>
                    {mix && <span className={`pill ${ok ? "ok" : "warn"}`}>{ok ? `Prêt DoP ${dopRate / 1000} kHz` : "DoP non actif"}</span>}
                  </SetRow>
                  <Advanced forceOpen={qn !== ""}>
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
                </>
              );
            })()}
          </section>
        </SetGroup>
      )}
      {show("Liens de partage") && (
        <SetGroup icon="link" title={t("Liens de partage actifs")} open={qn !== "" || openSec === "shares"} onToggle={() => setOpenSec(openSec === "shares" ? null : "shares")}>
          <section className="set-card">
            <h2>Liens de partage actifs</h2>
            {shares.length === 0 && <div className="empty">Aucun lien — partagez une piste (barre de lecture), un album ou une playlist.</div>}
            {shares.map((sh) => (
              <div key={sh.token} className="share-row">
                <span className="badge">{sh.kind}</span>
                <span className="share-title">{sh.title}</span>
                <code className="share-url">{api.shareUrl(sh.token)}</code>
                <button className="icon-btn" title="Copier le lien" onClick={async () => { await navigator.clipboard?.writeText(api.shareUrl(sh.token)).catch(() => { }); say("Lien copié dans le presse-papiers"); }}><Icon name="copy" size={16} /></button>
                <button className="icon-btn" title="Ouvrir dans un onglet" onClick={() => window.open(api.shareUrl(sh.token), "_blank")}><Icon name="link" size={16} /></button>
                <button className="icon-btn danger" title="Révoquer ce lien" onClick={async () => { try { await api.deleteShare(sh.token); say("Lien révoqué"); loadShares(); } catch (e) { say(e instanceof Error ? e.message : String(e)); } }}><Icon name="trash" size={16} /></button>
              </div>
            ))}
          </section>
        </SetGroup>
      )}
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
      {/* #496 : modale « Avis de mise à jour » partagée (UpdateModal). */}
      {updOpen && (
        <UpdateModal initialInfo={update} refreshOnOpen
          onClose={() => setUpdOpen(false)}
          onInstalled={(i) => { setNeedsRestart(true); setUpdate(i); loadUpdate(); }}
          onRestarted={() => { setNeedsRestart(false); setUpdOpen(false); }}
          say={say} />
      )}
      {show("Rip CD", "Ripper un CD audio avec whipper (AccurateRip)") && (
        <SetGroup icon="disc" title={`${t("Rip CD")} — whipper`} open={qn !== "" || openSec === "rip"} onToggle={() => setOpenSec(openSec === "rip" ? null : "rip")}>
          <RipCdCard say={say} />
        </SetGroup>
      )}
      {show("Spotify Connect", "Écouter Spotify sur Auris depuis l'app Spotify (librespot)") && (
        <SetGroup icon="spotify" title={`${t("Spotify Connect")} — librespot`} open={qn !== "" || openSec === "spotify"} onToggle={() => setOpenSec(openSec === "spotify" ? null : "spotify")}>
          <SpotifyCard settings={settings} updateSettings={updateSettings} say={say} />
        </SetGroup>
      )}
      {show("Bluetooth", "Sortir le son vers un casque / une enceinte Bluetooth (A2DP)") && (
        <SetGroup icon="bluetooth" title={`${t("Bluetooth")} — ${t("Sortie audio")}`} open={qn !== "" || openSec === "bluetooth"} onToggle={() => setOpenSec(openSec === "bluetooth" ? null : "bluetooth")}>
          <BluetoothCard settings={settings} updateSettings={updateSettings} say={say} />
        </SetGroup>
      )}
      {show("CamillaDSP", "Déléguer le traitement audio (convolution, correction de pièce) à une instance CamillaDSP") && (
        <SetGroup icon="wave" title="CamillaDSP — convolution / correction de pièce" open={qn !== "" || openSec === "camilla"} onToggle={() => setOpenSec(openSec === "camilla" ? null : "camilla")}>
          <CamillaCard settings={settings} updateSettings={updateSettings} say={say} />
        </SetGroup>
      )}
    </div>
  );
}

// ---------- Spotify Connect (librespot) — #24 ----------

export function SpotifyCard({ settings, updateSettings, say }: {
  settings: Settings;
  updateSettings: (patch: (s: Settings) => Settings, ok?: string) => Promise<void>;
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
          <input type="password" value={sp.password} placeholder="mot de passe (ou vide si credentials.json)" style={{ width: 280 }}
            onChange={(e) => set("password", e.target.value)} />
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

// ---------- Sortie audio Bluetooth (BlueZ bluetoothctl) — #34 ----------



export function BluetoothCard({ settings, updateSettings, say }: {

  settings: Settings;

  updateSettings: (patch: (s: Settings) => Settings, ok?: string) => Promise<void>;

  say: (m: string) => void;

}) {

  const bt = settings.bluetooth;

  const [st, setSt] = useState<BtStatus | null>(null);

  const [busy, setBusy] = useState("");

  const load = useCallback(() => { api.bluetoothStatus().then(setSt).catch(() => { }); }, []);

  useEffect(() => {

    load();

    const iv = setInterval(load, 5000);

    return () => clearInterval(iv);

  }, [load]);

  const set = <K extends keyof BluetoothSettings>(k: K, v: BluetoothSettings[K]) =>

    updateSettings((s) => ({ ...s, bluetooth: { ...s.bluetooth, [k]: v } }));

  const run = async (label: string, fn: () => Promise<BtStatus>) => {

    setBusy(label);

    try { setSt(await fn()); say(`${label} OK`); }

    catch (e) { say(e instanceof Error ? e.message : String(e)); }

    finally { setBusy(""); load(); }

  };

  const useOutput = async (mac: string) => {

    setBusy(mac);

    try { await api.bluetoothOutput(mac); say(`${t("Utiliser comme sortie")} OK`); }

    catch (e) { say(e instanceof Error ? e.message : String(e)); }

    finally { setBusy(""); load(); }

  };



  const mgmt = !st

    ? t("Chargement…")

    : !st.available

      ? st.management === "os"

        ? "Gestion Bluetooth par le système : appairez dans les réglages de l'OS, les périphériques connectés apparaissent comme sorties audio (barre de lecture)."

        : "bluetoothctl introuvable — installez bluez (Linux) ou définissez AURIS_BLUETOOTHCTL_BIN."

      : `bluetoothctl ${st.version} · adaptateur ${st.adapter_on ? "allumé" : "éteint"}`;



  return (

    <section className="set-card">

      <h2>{t("Bluetooth")} — {t("Sortie audio")}</h2>

      <SetRow label={t("Sortie Bluetooth")} desc="Sortir le son vers un casque / une enceinte Bluetooth (profil A2DP).">

        <Switch checked={bt.enabled} label={t("Sortie Bluetooth")} onChange={(v) => set("enabled", v)} />

      </SetRow>

      <SetRow label={t("Reconnexion automatique")} desc="Reconnecter au démarrage les appareils Bluetooth de confiance (Linux/BlueZ).">

        <Switch checked={bt.auto_connect} label={t("Reconnexion automatique")} onChange={(v) => set("auto_connect", v)} />

      </SetRow>

      <SetRow label={t("Périphérique préféré")} desc="MAC (AA:BB:CC:DD:EE:FF, Linux) ou fragment du nom (Windows). Vide = aucun.">

        <input type="text" value={bt.preferred} placeholder="AA:BB:CC:DD:EE:FF" style={{ width: 220 }}

          onChange={(e) => set("preferred", e.target.value)} />

      </SetRow>

      <SetRow label={t("État")} desc={mgmt}>

        <div style={{ display: "flex", gap: 8, alignItems: "center" }}>

          {st && (

            <span className={`pill ${st.error ? "warn" : st.available ? "ok" : ""}`}>

              {st.available ? (st.adapter_on ? t("Adaptateur allumé") : t("Adaptateur éteint")) : t("Indisponible")}

            </span>

          )}

          <button className="btn sm" disabled={!bt.enabled || !st?.available || busy !== ""}

            onClick={() => run(st?.scanning ? t("Arrêter le scan") : t("Rechercher des appareils"), () => api.bluetoothScan(!st?.scanning))}>

            <Icon name="search" size={16} /> {st?.scanning ? t("Arrêter le scan") : t("Rechercher des appareils")}

          </button>

        </div>

      </SetRow>

      {st && st.found.length > 0 && (

        <SetRow label={t("Appareils détectés")} desc="Résultats du dernier scan Bluetooth.">

          <div style={{ display: "flex", flexDirection: "column", gap: 4, alignItems: "flex-end" }}>

            {st.found.map((d) => (

              <div key={d.mac} style={{ display: "flex", gap: 8, alignItems: "center" }}>

                <span>{d.name || d.mac}</span>

                <button className="btn sm" disabled={busy !== ""} onClick={() => run(t("Appairer"), () => api.bluetoothPair(d.mac))}>{t("Appairer")}</button>

              </div>

            ))}

          </div>

        </SetRow>

      )}

      {st && st.devices.length > 0 && (

        <SetRow label={t("Appareils connus")} desc="Appareils appairés (BlueZ).">

          <div style={{ display: "flex", flexDirection: "column", gap: 4, alignItems: "flex-end" }}>

            {st.devices.map((d) => (

              <div key={d.mac} style={{ display: "flex", gap: 6, alignItems: "center", flexWrap: "wrap", justifyContent: "flex-end" }}>

                <span>{d.name || d.mac}{d.audio ? " · A2DP" : ""}</span>

                {d.connected && <span className="pill ok">{t("Connecté")}</span>}

                {d.trusted && <span className="pill">{t("Fiable")}</span>}

                {d.connected && d.audio && (

                  <button className="btn sm" disabled={busy !== ""} onClick={() => useOutput(d.mac)}>{t("Utiliser comme sortie")}</button>

                )}

                {d.connected

                  ? <button className="btn sm" disabled={busy !== ""} onClick={() => run(t("Déconnecter"), () => api.bluetoothDisconnect(d.mac))}>{t("Déconnecter")}</button>

                  : <button className="btn sm" disabled={busy !== ""} onClick={() => run(t("Connecter"), () => api.bluetoothConnect(d.mac))}>{t("Connecter")}</button>}

                <button className="btn sm" disabled={busy !== ""} onClick={() => run(t("Confiance"), () => api.bluetoothTrust(d.mac, !d.trusted))}>

                  {d.trusted ? t("Retirer la confiance") : t("Confiance")}

                </button>

                <button className="btn danger sm" disabled={busy !== ""} onClick={() => run(t("Oublier"), () => api.bluetoothRemove(d.mac))}>{t("Oublier")}</button>

              </div>

            ))}

          </div>

        </SetRow>

      )}

      {st && st.bt_outputs.length > 0 && (

        <SetRow label={t("Sorties Bluetooth")} desc="Sorties audio Bluetooth connectées (aussi dans la barre de lecture).">

          <div style={{ display: "flex", flexDirection: "column", gap: 4, alignItems: "flex-end" }}>

            {st.bt_outputs.map((o) => (

              <div key={o.name} style={{ display: "flex", gap: 8, alignItems: "center" }}>

                <span>{o.name}</span>

                {o.mac && (

                  <button className="btn sm" disabled={busy !== ""} onClick={() => useOutput(o.mac!)}>{t("Utiliser comme sortie")}</button>

                )}

              </div>

            ))}

          </div>

        </SetRow>

      )}

    </section>

  );

}



// ---------- Pont CamillaDSP (convolution / correction de pièce) — #82 ----------

export function CamillaCard({ settings, updateSettings, say }: {
  settings: Settings;
  updateSettings: (patch: (s: Settings) => Settings, ok?: string) => Promise<void>;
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

// ---------- Rip CD (whipper) — #27 ----------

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

// ---------- Bannière DoP (lecture DSD sur DAC USB, Windows) ----------

/** Correspondance nom cpal ("Casque (2- iBasso-DC03-Pro)") vs nom WASAPI ("Casque (iBasso-DC03-Pro)"). */
export function sameDevice(a: string, b: string): boolean {
  const norm = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");
  const x = norm(a), y = norm(b);
  return x.length > 0 && y.length > 0 && (x.includes(y) || y.includes(x));
}

export function DopBanner({ carrier, dop, deviceName, backend, say, onChanged }: { carrier: number; dop: DopStatus; deviceName: string | null; backend: string | null; say: (m: string) => void; onChanged: () => void }) {
  const [busy, setBusy] = useState(false);
  const dev = dop.devices.find((d) => deviceName != null && sameDevice(d.name, deviceName));
  const mix = dev?.mix ?? null;
  // Le mix format Windows ne concerne que la sortie partagée (backend cpal) :
  // en WASAPI exclusif ou en lecture navigateur, le flux DoP ouvre le device
  // (ou le navigateur) directement — le mixeur est contourné, l'avertissement
  // n'a plus lieu d'être.
  if (backend !== "cpal") return null;
  // RAS si le mix tourne déjà à la fréquence de la porteuse : aucun
  // rééchantillonnage, donc aucun risque de bruit (même en float 32 bits).
  // Avertissement seulement si les fréquences diffèrent (le flux DoP sera
  // rééchantillonné -> bruit) ou si le pilote refuserait le format.
  if (!dop.windows || !mix || mix.rate === carrier) return null;
  const run = async (fn: () => Promise<{ message: string }>) => {
    setBusy(true);
    try { say((await fn()).message); onChanged(); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(false); }
  };
  return (
    <div className="dop-banner">
      <span className="pill warn">DoP</span>
      <span className="dop-text">
        Le DAC n'est pas réglé pour le DoP (mix actuel : <b>{fmtMix(mix)}</b>, porteuse : <b>24 bits / {carrier} Hz</b>) — le .dsf risque de sortir en bruit.
        Appliquez le format au repos, puis rebranchez le DAC ou redémarrez Audio Windows.
      </span>
      <button className="btn sm" disabled={busy} onClick={() => run(() => api.dopSetup(carrier, deviceName))}>
        Appliquer 24 bits / {carrier} Hz
      </button>
      <button className="btn ghost sm" disabled={busy} onClick={() => run(() => api.restartAudio())}>
        Redémarrer Audio Windows
      </button>
    </div>
  );
}

export function StreamCacheRow({
  enabled,
  streamCache,
  busy,
  onToggle,
  onClear,
}: {
  enabled: boolean;
  streamCache: StreamCacheInfo | null;
  busy: boolean;
  onToggle: (v: boolean) => void;
  onClear: () => void;
}) {
  return (
    <SetRow
      label={t("Cache des flux Archive.org")}
      desc={t("Mise en cache progressive des pistes, pré-roll et préchargement. Quota LRU : 2 Go.")}
    >
      <div style={{ display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
        <Switch checked={enabled} label={t("Cache des flux Archive.org")} onChange={onToggle} />
        {streamCache && (
          <span className="badge">
            {fmtBytes(streamCache.bytes)} / {fmtBytes(streamCache.quota_bytes)} · {t("{count} piste(s) en cache", { count: streamCache.files })}
          </span>
        )}
        <button className="btn ghost sm" disabled={busy} onClick={onClear}>
          {busy ? "…" : t("Vider le cache")}
        </button>
      </div>
    </SetRow>
  );
}

// ---------- Barre de lecture ----------

/// Mode affichage plein écran « de loin » pour écran HDMI (#42) :
/// pochette XXL + horloge + contrôles tactiles, curseur masqué après 3 s d'inactivité.
