import { useCallback, useEffect, useState } from "react";
import { Icon } from "../../Icon";
import {
  api,
  type ModulesSettings,
  type Packs,
  type Settings,
  type ThemeCatalogResponse,
  type ThemePackManifest,
} from "../../api";
import { BackgroundCards, ThemeCards } from "../../components/AppearanceCards";
import { Switch } from "../../components/Switch";
import { t } from "../../i18n";
import { ACCENT_PRESETS } from "../../text";
import { TEXT_SCALE_LABELS, TEXT_SCALE_LEVELS } from "../../textscale";
import { CORE_MODULES, filterThemes, themeSettingValue } from "../../themeCatalog";
import { SetRow, type SettingsSection, type ShowFn, type UpdateSettingsFn } from "./primitives";
import type { Say } from "../../components/Toast";

export function useAppearancePacksSections({
  settings,
  packs,
  updateSettings,
  refresh,
  say,
  show,
}: {
  settings: Settings | null;
  packs: Packs | null;
  updateSettings: UpdateSettingsFn;
  refresh: () => Promise<void>;
  say: Say;
  show: ShowFn;
}): SettingsSection[] {
  // Community CSS theme / JSON locale pack editor (#41).
  const [packKind, setPackKind] = useState<"theme" | "locale">("theme");
  const [packId, setPackId] = useState("");
  const [packBody, setPackBody] = useState("");
  const [packBusy, setPackBusy] = useState(false);

  // Community theme catalog and active theme manifest schema (#155).
  const [tc, setTc] = useState<ThemeCatalogResponse | null>(null);
  const [tcErr, setTcErr] = useState("");
  const [tcQ, setTcQ] = useState("");
  const [tcBusy, setTcBusy] = useState("");
  const [regUrl, setRegUrl] = useState("");
  const [schema, setSchema] = useState<ThemePackManifest | null>(null);

  const loadTc = useCallback((forceRefresh = false) => {
    setTcErr("");
    api.themesCatalog(forceRefresh).then(setTc).catch((e) => setTcErr(e instanceof Error ? e.message : String(e)));
  }, []);

  useEffect(() => { loadTc(); }, [loadTc]);

  const registryUrl = settings?.themes.registry_url;
  useEffect(() => {
    if (registryUrl !== undefined) setRegUrl(registryUrl);
  }, [registryUrl]);

  const activeTheme = settings?.appearance.theme;
  useEffect(() => {
    setSchema(null);
    if (activeTheme && !["dark", "light", "system"].includes(activeTheme)) {
      api.themeSchema(activeTheme).then(setSchema).catch(() => setSchema(null));
    }
  }, [activeTheme]);

  if (!settings) return [];

  const ap = settings.appearance;
  const ts = ap.theme_settings ?? {};

  const setAppearance = <K extends keyof Settings["appearance"]>(k: K, v: Settings["appearance"][K]) =>
    updateSettings((s) => ({ ...s, appearance: { ...s.appearance, [k]: v } }));

  const setThemeSetting = (key: string, v: string) =>
    updateSettings((s) => ({ ...s, appearance: { ...s.appearance, theme_settings: { ...(s.appearance.theme_settings ?? {}), [key]: v } } }));

  const toggleModule = async (id: keyof ModulesSettings, on: boolean) => {
    const next = { ...settings.modules, [id]: on };
    try {
      const back = await api.settingsModules(next);
      await updateSettings((s) => ({ ...s, modules: back }));
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
  };

  const savePack = async () => {
    const id = packId.trim();
    if (!id || !packBody.trim() || packBusy) return;
    setPackBusy(true);
    try {
      if (packKind === "theme") await api.saveThemePack(id, packBody);
      else await api.saveLocalePack(id, packBody);
      say(t("Pack « {id} » enregistré", { id }));
      setPackId("");
      setPackBody("");
      await refresh();
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setPackBusy(false); }
  };

  const delPack = async (kind: "theme" | "locale", id: string) => {
    try {
      if (kind === "theme") await api.deleteThemePack(id);
      else await api.deleteLocalePack(id);
      say(t("Pack « {id} » supprimé", { id }));
      await refresh();
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
  };

  const applyRegistry = async () => {
    const url = regUrl.trim();
    if (!url) return;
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
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setTcBusy(""); }
  };

  return [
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
            f.text().then(setPackBody).catch((err) => say(String(err), "error"));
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
                  try { setPackBody(await api.packThemeCss(th.id)); } catch (e) { say(String(e), "error"); }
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
                  try { setPackBody(await api.packLocaleJson(lo.id)); } catch (e) { say(String(e), "error"); }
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
  ];
}
