import { Icon } from "../Icon";

import { api, type CatalogResponse, type PluginInfo, type Settings } from "../api";

import { Switch } from "../components/Switch";

import { t } from "../i18n";

import { categoryLabelKey, filterCatalog, presentCategories } from "../pluginCatalog";
import type { Say } from "../components/Toast";

import { useCallback, useEffect, useState } from "react";

type Tab = "installed" | "catalog";

export function PluginsView({
  act,
  say,
  settings,
  updateSettings,
}: {
  act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>;
  say: Say;
  settings: Settings | null;
  updateSettings: (patch: (s: Settings) => Settings, okMsg?: string) => Promise<void>;
}) {
  const [tab, setTab] = useState<Tab>("installed");
  const [plugins, setPlugins] = useState<PluginInfo[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [path, setPath] = useState("");
  const [testResult, setTestResult] = useState<Record<string, string>>({});

  // Catalogue communautaire (#154)
  const [catalog, setCatalog] = useState<CatalogResponse | null>(null);
  const [catQ, setCatQ] = useState("");
  const [catCat, setCatCat] = useState("");
  const [regUrl, setRegUrl] = useState("");
  const [installing, setInstalling] = useState<Record<string, "busy" | "error">>({});
  const [installErr, setInstallErr] = useState<Record<string, string>>({});

  const reload = useCallback(async () => {
    try { setPlugins(await api.plugins()); setErr(null); }
    catch (e) { const m = e instanceof Error ? e.message : String(e); setErr(m); say(m, "error"); }
  }, [say]);

  const reloadCatalog = useCallback(async (refresh = false) => {
    try { setCatalog(await api.pluginsCatalog(refresh)); }
    catch (e) { say(t("Catalogue indisponible : {e}", { e: e instanceof Error ? e.message : String(e) }), "error"); }
  }, [say]);

  useEffect(() => { reload(); }, [reload]);
  useEffect(() => {
    if (tab === "catalog" && !catalog) void reloadCatalog();
    if (settings) setRegUrl(settings.plugins.registry_url);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tab, settings?.plugins.registry_url]);

  const catLabel = (c: string) => t(categoryLabelKey(c));

  const installFromCatalog = async (id: string) => {
    setInstalling((m) => ({ ...m, [id]: "busy" }));
    setInstallErr((m) => ({ ...m, [id]: "" }));
    try {
      await api.pluginInstallFromCatalog(id);
      say(t("Plugin installé et activé"));
      setInstalling((m) => ({ ...m, [id]: undefined as never }));
      await reload();
      await reloadCatalog(true);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setInstalling((m) => ({ ...m, [id]: "error" }));
      setInstallErr((m) => ({ ...m, [id]: msg }));
    }
  };

  const installedIds = new Set((plugins ?? []).map((p) => p.id));
  const filtered = catalog ? filterCatalog(catalog.plugins, catQ, catCat) : [];
  const cats = catalog ? presentCategories(catalog.plugins) : [];

  return (
    <div className="plugins-view">
      <div className="section-head">
        <h1><Icon name="puzzle" size={28} /> {t("Plugins")}</h1>
        <div className="seg">
          <button className={`seg-btn ${tab === "installed" ? "active" : ""}`} onClick={() => setTab("installed")}>
            {t("Installés")}{plugins ? ` (${plugins.length})` : ""}
          </button>
          <button className={`seg-btn ${tab === "catalog" ? "active" : ""}`} onClick={() => setTab("catalog")}>
            {t("Catalogue")}
          </button>
        </div>
        <button className="btn ghost sm" onClick={() => (tab === "catalog" ? reloadCatalog(true) : reload())}>
          <Icon name="refresh" size={16} /> {t("Actualiser")}
        </button>
      </div>

      {tab === "installed" && (
        <>
          <p className="empty" style={{ marginTop: 0 }}>
            {t("Plugins communautaires Auris (manifeste auris-plugin.toml + binaire, JSON-RPC sur stdio). Installez depuis le catalogue ou un répertoire local contenant le manifeste.")}
          </p>

          <div className="section-head">
            <h2>{t("Installer depuis un dossier local")}</h2>
            <div className="mr-newgroup">
              <input type="text" value={path} placeholder={t("Chemin du dossier du plugin (ex: C:\\plugins\\mon-plugin)")} style={{ width: 320 }}
                onChange={(e) => setPath(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter" && path.trim()) { act(async () => { await api.pluginInstall(path.trim()); setPath(""); await reload(); }, t("Plugin installé")); } }} />
              <button className="btn sm" disabled={!path.trim()}
                onClick={() => act(async () => { await api.pluginInstall(path.trim()); setPath(""); await reload(); }, t("Plugin installé"))}>
                <Icon name="plus" size={16} /> {t("Installer")}
              </button>
            </div>
          </div>

          {err
            ? (<div className="empty">
                <p>{t("Impossible de charger les plugins : {e}", { e: err })}</p>
                <button className="btn" onClick={reload}><Icon name="refresh" size={16} /> {t("Réessayer")}</button>
              </div>)
            : plugins === null && <div className="empty">{t("Chargement…")}</div>}
          {plugins?.length === 0 && <div className="empty">{t("Aucun plugin installé.")}</div>}

          <div className="mr-peers" style={{ flexDirection: "column", alignItems: "stretch" }}>
            {plugins?.map((p) => (
              <div className="mr-peer" key={p.id} style={{ justifyContent: "space-between" }}>
                <span className="row-ico"><Icon name="puzzle" size={20} /></span>
                <div style={{ flex: 1 }}>
                  <div className="mr-name">
                    {p.name} <span className="badge">{catLabel(p.category)}</span>{" "}
                    <span className="badge">{p.version}</span>{" "}
                    {p.running && <span className="badge live">{t("en cours")}</span>}
                    {!p.enabled && <span className="badge">{t("désactivé")}</span>}
                  </div>
                  <div className="mr-base">
                    {p.id} · {p.license}{p.authors.length ? ` · ${p.authors.join(", ")}` : ""}
                    {p.description ? ` — ${p.description}` : ""}
                  </div>
                  <div className="mr-base" style={{ opacity: 0.7 }}>{p.dir}</div>
                  {p.last_error && <div className="mr-base" style={{ color: "var(--err-ink, #ff6b6b)" }}>{p.last_error}</div>}
                  {testResult[p.id] && (
                    <pre style={{ margin: "6px 0 0", fontSize: 11, maxHeight: 120, overflow: "auto", background: "var(--bg)", padding: 8, borderRadius: 8 }}>
                      {testResult[p.id]}
                    </pre>
                  )}
                </div>
                <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
                  <Switch checked={p.enabled} label={t("Activer / désactiver")}
                    onChange={(v) => act(async () => { v ? await api.pluginEnable(p.id) : await api.pluginDisable(p.id); await reload(); }, v ? t("Plugin activé") : t("Plugin désactivé"))} />
                  <button className="btn ghost sm" title={t("Tester le plugin (manifest.get + capabilities.list)")}
                    onClick={() => act(async () => {
                      const r = await api.pluginTest(p.id) as Record<string, unknown>;
                      setTestResult((tr) => ({ ...tr, [p.id]: JSON.stringify(r, null, 2).slice(0, 2000) }));
                    })}>
                    <Icon name="flame" size={15} /> {t("Tester")}
                  </button>
                  <button className="btn ghost sm" title={t("Désinstaller le plugin")}
                    onClick={() => act(async () => { await api.pluginUninstall(p.id); await reload(); }, t("Plugin désinstallé"))}>
                    <Icon name="trash" size={15} />
                  </button>
                </div>
              </div>
            ))}
          </div>
        </>
      )}

      {tab === "catalog" && (
        <>
          <div className="section-head" style={{ flexWrap: "wrap", gap: 8 }}>
            <input type="text" value={catQ} placeholder={t("Rechercher dans le catalogue…")} style={{ width: 260 }}
              onChange={(e) => setCatQ(e.target.value)} />
            <div className="seg">
              <button className={`seg-btn ${catCat === "" ? "active" : ""}`} onClick={() => setCatCat("")}>{t("Toutes")}</button>
              {cats.map((c) => (
                <button key={c} className={`seg-btn ${catCat === c ? "active" : ""}`} onClick={() => setCatCat(c)}>{catLabel(c)}</button>
              ))}
            </div>
            <div className="mr-newgroup">
              <input type="text" value={regUrl} title={t("URL du registre")} placeholder={t("URL du registre")} style={{ width: 300 }}
                onChange={(e) => setRegUrl(e.target.value)} />
              <button className="btn ghost sm" disabled={!settings || regUrl.trim() === settings.plugins.registry_url}
                onClick={() => act(async () => {
                  await updateSettings((s) => ({ ...s, plugins: { ...s.plugins, registry_url: regUrl.trim() } }));
                  await reloadCatalog(true);
                }, t("Registre mis à jour"))}>
                {t("Appliquer")}
              </button>
            </div>
          </div>
          {catalog && catalog.cached && (
            <p className="empty" style={{ marginTop: 4 }}>{t("Catalogue en cache local (moins d'une heure). « Actualiser » pour re-télécharger.")}</p>
          )}

          {!catalog && <div className="empty">{t("Chargement…")}</div>}
          {catalog && catalog.plugins.length === 0 && <div className="empty">{t("Le catalogue est vide.")}</div>}
          {catalog && catalog.plugins.length > 0 && filtered.length === 0 && (
            <div className="empty">{t("Aucun plugin ne correspond à la recherche.")}</div>
          )}

          <div className="mr-peers" style={{ flexDirection: "column", alignItems: "stretch" }}>
            {filtered.map((e) => {
              const installed = installedIds.has(e.id);
              const state = installing[e.id];
              return (
                <div className="mr-peer" key={e.id} style={{ justifyContent: "space-between" }}>
                  <span className="row-ico"><Icon name="puzzle" size={20} /></span>
                  <div style={{ flex: 1 }}>
                    <div className="mr-name">
                      {e.name} <span className="badge">{catLabel(e.category)}</span>{" "}
                      <span className="badge">{e.version}</span>{" "}
                      <span className="badge">{e.license}</span>
                      {installed && <span className="badge ok">{t("Installé")}</span>}
                    </div>
                    <div className="mr-base">
                      {e.id}{e.authors.length ? ` · ${e.authors.join(", ")}` : ""}
                      {e.homepage ? ` · ${e.homepage}` : ""}
                    </div>
                    {e.description && <div className="mr-base">{e.description}</div>}
                    {installErr[e.id] && <div className="mr-base" style={{ color: "var(--err-ink, #ff6b6b)" }}>{installErr[e.id]}</div>}
                  </div>
                  <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
                    {installed ? (
                      <span className="badge ok">{t("Installé")}</span>
                    ) : (
                      <button className="btn sm" disabled={state === "busy"}
                        onClick={() => void installFromCatalog(e.id)}>
                        <Icon name="download" size={15} /> {state === "busy" ? t("Installation…") : t("Installer")}
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </>
      )}
    </div>
  );
}
