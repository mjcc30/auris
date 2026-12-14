import { Icon } from "../Icon";
import { api, makeSource, type InputDevice, type MountInfo, type ScanStatus, type Source, type SourceHealth } from "../api";
import { FsPicker } from "../components/FsPicker";
import { Switch } from "../components/Switch";
import { t } from "../i18n";
import { isScannableKind, kindIconName, kindLabel, type SourceKindTab } from "../sources";
import { scanPct, scanPhaseKind } from "../scanProgress";
import { labelOf, statusOf } from "../sourcehealth";
import { slugify } from "../text";
import { useCallback, useEffect, useRef, useState } from "react";

export function Sources({ sources, refresh, say }: { sources: Source[]; refresh: () => Promise<void>; say: (m: string) => void }) {
  const [modal, setModal] = useState<null | { mode: "add" } | { mode: "edit"; source: Source }>(null);
  const [health, setHealth] = useState<Record<string, SourceHealth>>({});
  const [probing, setProbing] = useState<string | null>(null);
  const [oauth, setOauth] = useState<Record<string, { connected: boolean; pending: boolean; expired?: boolean | null; canRefresh?: boolean | null }>>({});
  // #290 : popup bloquée (about:blank) -> modale avec l'URL d'autorisation à copier
  const [oauthModal, setOauthModal] = useState<{ url: string; redirect: string } | null>(null);
  // #289 Qobuz / #540 Tidal : source id + kind pour la modale « coller un token »
  const [tokenModal, setTokenModal] = useState<{ id: string; kind: "qobuz" | "tidal" } | null>(null);
  const [connecting, setConnecting] = useState<string | null>(null);
  const [testing, setTesting] = useState<string | null>(null); // #538 test de lecture Qobuz

  useEffect(() => {
    api.sourcesHealth()
      .then((list) => {
        const m: Record<string, SourceHealth> = {};
        for (const h of list) m[h.source_id] = h;
        setHealth(m);
      })
      .catch(() => {});
  }, []);

  // État de connexion des sources Tidal (#290) et Qobuz (#289) : rechargé à chaque changement de liste.
  const loadOauth = async (list: Source[]) => {
    const m: Record<string, { connected: boolean; pending: boolean; expired?: boolean | null; canRefresh?: boolean | null }> = {};
    await Promise.all(list.filter((s) => s.kind === "tidal" || s.kind === "qobuz").map(async (s) => {
      try { m[s.id] = await api.oauthStatus(s.id); } catch { /* source indisponible */ }
    }));
    setOauth(m);
  };

  useEffect(() => { loadOauth(sources); }, [sources]);

  const connectTidal = async (id: string) => {
    setConnecting(id);
    try {
      const r = await api.oauthStart(id);
      // no "noopener": with it window.open always returns null and we could not tell a blocked popup from a successful one (#290)
      const popup = window.open(r.authorizeUrl, "_blank"); // #507 : camelCase (contrat backend)
      if (!popup) setOauthModal({ url: r.authorizeUrl, redirect: r.redirectUri });
      say(t("Connexion Tidal — validez dans l'onglet ouvert"));
      let ok = false;
      for (let i = 0; i < 30; i++) {
        await new Promise((res) => setTimeout(res, 2000));
        const st = await api.oauthStatus(id).catch(() => null);
        if (st) setOauth((prev) => ({ ...prev, [id]: st }));
        if (st?.connected) { ok = true; say(t("Compte Tidal connecté")); break; }
      }
      // #540 — ne pas laisser « Connexion… » tourner en silence : le flux
      // redirect peut être bloqué (popup, redirect_uri non enregistrée…)
      if (!ok) say(t("Connexion Tidal non finalisée après 60 s — collez un token avec le bouton clé, ou relancez « Connecter »"));
    } catch (e) {
      say(String(e));
    } finally {
      setConnecting(null);
      await loadOauth(sources);
    }
  };

  const disconnectTidal = async (id: string) => {
    try {
      await api.oauthLogout(id);
      say(t("Compte Tidal déconnecté"));
      await loadOauth(sources);
    } catch (e) {
      say(String(e));
    }
  };

  const probe = async (id: string) => {
    setProbing(id);
    try {
      const h = await api.probeSource(id);
      setHealth((prev) => ({ ...prev, [id]: h }));
    } catch (e) {
      say(String(e));
    } finally {
      setProbing(null);
    }
  };

  // #538 — test de lecture d'une source (Qobuz) : sonde serveur, l'URL signée n'est jamais renvoyée
  const testPlayback = async (id: string) => {
    setTesting(id);
    try {
      say(formatTestResult(await api.testSourcePlayback(id)));
    } catch (e) {
      say(String(e));
    } finally {
      setTesting(null);
    }
  };

  // #464 : réordonnancement par drag & drop de la ligne entière (pas de
  // flèches) ; le clavier reste dispo via ↑/↓ sur la ligne focusée.
  const [dragIdx, setDragIdx] = useState<number | null>(null);
  const moveTo = async (id: string, to: number) => {
    try {
      await api.moveSourceTo(id, to);
      await refresh();
    } catch (e) {
      say(String(e));
    }
  };

  // #463 : scan par source, réservé aux sources fichiers (local/usb/smb/upnp).
  // La barre de progression (#319) vit ici, déplacée depuis la vue Bibliothèque.
  const [scanningId, setScanningId] = useState<string | null>(null);
  const [scanInfo, setScanInfo] = useState<ScanStatus | null>(null);
  const scanTimer = useRef<number | null>(null);
  const stopScanPoll = useCallback(() => {
    if (scanTimer.current) { window.clearInterval(scanTimer.current); scanTimer.current = null; }
  }, []);
  const pollScan = useCallback(async () => {
    try {
      const st = await api.scanStatus();
      setScanInfo(st);
      if (!st.running) {
        stopScanPoll();
        setScanningId(null);
        say(t("Scan terminé : {added} ajoutés, {errors} erreurs", { added: st.added, errors: st.errors }));
        refresh();
      }
    } catch { /* réseau coupé : on retente au prochain tick */ }
  }, [refresh, say, stopScanPoll]);
  const startScanPoll = useCallback(() => {
    stopScanPoll();
    scanTimer.current = window.setInterval(pollScan, 800);
  }, [pollScan, stopScanPoll]);
  // Un scan peut déjà tourner (lancé depuis une autre page) : on reprend le poll.
  useEffect(() => {
    api.scanStatus().then((st) => { if (st.running) { setScanningId(st.source_id); setScanInfo(st); startScanPoll(); } }).catch(() => {});
    return stopScanPoll;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const scanSource = async (s: Source) => {
    setScanningId(s.id);
    try {
      await api.scan(s.id);
      say(t("Scan de « {name} » lancé", { name: s.name }));
      startScanPoll();
    } catch (e) { say(e instanceof Error ? e.message : String(e)); setScanningId(null); }
  };

  const srcSummary = (s: Source): string => {
    const r = s as Record<string, unknown>;
    switch (s.kind) {
      case "local": case "usb": return String(r.path ?? "");
      case "smb": return `smb://${r.host}/${r.share}${r.base_path ? `/${r.base_path}` : ""}`;
      case "radio": case "http": return String(r.url ?? r.base_url ?? "");
      case "upnp": return String(r.url ?? "");
      case "qobuz": return `${String(r.user ?? "")} · ${String(r.quality ?? "hires")}`;
      case "tidal": return String(r.quality ?? "lossless");
      case "linein": return r.device ? String(r.device) : "entrée par défaut";
      default: return "";
    }
  };

  return (
    <div>
      <div className="toolbar">
        <div className="spacer" />
        <button className="btn" onClick={() => setModal({ mode: "add" })}><Icon name="plus" size={16} /> Ajouter une source</button>
      </div>

      {scanningId && scanInfo && (
        <div className="scan-progress">
          <div className="scan-progress-label">
            {scanInfo.source_name ? `${scanInfo.source_name} — ` : ""}
            {scanPhaseKind(scanInfo) === "collect"
              ? t("Découverte des fichiers… ({n})", { n: scanInfo.total })
              : t("Sonde {scanned} / {total}", { scanned: scanInfo.scanned, total: scanInfo.total })}
            {scanInfo.errors > 0 ? ` — ${t("{n} erreur(s)", { n: scanInfo.errors })}` : ""}
          </div>
          <div className="scan-progress-track">
            <div className={`fill${scanPct(scanInfo) === null ? " indeterminate" : ""}`} style={{ width: `${scanPct(scanInfo) ?? 100}%` }} />
          </div>
          {scanInfo.current && <div className="scan-progress-current">{scanInfo.current}</div>}
        </div>
      )}

      <h2>{t("Vos sources")}</h2>
      {sources.length === 0 && <div className="empty">{t("Aucune source configurée.")}</div>}
      {sources.map((s, idx) => {
        const st = statusOf(health[s.id]);
        const pillCls = st === "slow" ? "warn" : st;
        return (
        <div key={s.id} className={`src-card${dragIdx === idx ? " dragging" : ""}`} draggable tabIndex={0}
          aria-label={t("Déplacer la source « {name} »", { name: s.name })}
          onDragStart={(e) => { setDragIdx(idx); e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", String(idx)); }}
          onDragEnd={() => setDragIdx(null)}
          onDragOver={(e) => { if (dragIdx !== null && dragIdx !== idx) e.preventDefault(); }}
          onDrop={(e) => { e.preventDefault(); const from = dragIdx ?? Number(e.dataTransfer.getData("text/plain")); if (Number.isInteger(from) && from !== idx && from >= 0 && from < sources.length) void moveTo(sources[from].id, idx); setDragIdx(null); }}
          onKeyDown={(e) => { if (e.key === "ArrowUp" && idx > 0) { e.preventDefault(); void moveTo(s.id, idx - 1); } else if (e.key === "ArrowDown" && idx < sources.length - 1) { e.preventDefault(); void moveTo(s.id, idx + 1); } }}
        >
          <span className="src-ico"><Icon name={kindIconName(s.kind)} size={24} /></span>
          <span className="src-main">
            <span className="src-name">{s.name} <span className="badge">{kindLabel(s.kind)}</span></span>
            <span className="src-sum">{srcSummary(s)}</span>
          </span>
          <span className={`pill ${s.enabled ? "ok" : ""}`}>{s.enabled ? "Active" : "Désactivée"}</span>
          <span className={`pill ${pillCls}`} title={health[s.id]?.detail ?? t("Jamais testée")}>{labelOf(health[s.id])}</span>
          {s.kind === "qobuz" && (
            <button className="btn ghost sm" disabled={connecting === s.id}
              title={oauth[s.id]?.connected ? t("Se déconnecter du compte Qobuz") : t("Connecter le compte Qobuz avec un token de session")}
              onClick={() => (oauth[s.id]?.connected ? disconnectTidal(s.id) : setTokenModal({ id: s.id, kind: "qobuz" }))}>
              <Icon name="link" size={14} />
              {connecting === s.id ? t("Connexion…") : oauth[s.id]?.connected ? t("Connecté") : t("Connecter")}
            </button>
          )}
          {(s.kind === "qobuz" || s.kind === "tidal") && (
            <button className="icon-btn" title={t("Tester la lecture (résout une URL signée)")} disabled={testing === s.id}
              onClick={() => testPlayback(s.id)}>
              {testing === s.id ? <Icon name="refresh" size={18} className="spin" /> : <Icon name="play" size={18} filled />}
            </button>
          )}
          {s.kind === "tidal" && (
            <>
              {/* #290 : session expirée -> pastille d'alerte + « Reconnecter » (le renouvellement auto a échoué ou n'existe pas) */}
              {oauth[s.id]?.expired === true && (
                <span className="pill warn" title={t("Le jeton Tidal a expiré — reconnectez-vous par redirection OAuth")}>{t("Session expirée")}</span>
              )}
              <button className="btn ghost sm" disabled={connecting === s.id}
                title={oauth[s.id]?.connected && !oauth[s.id]?.expired ? t("Se déconnecter du compte Tidal") : t("Connecter le compte Tidal par redirection OAuth")}
                onClick={() => (oauth[s.id]?.connected && !oauth[s.id]?.expired ? disconnectTidal(s.id) : connectTidal(s.id))}>
                <Icon name="link" size={14} />
                {connecting === s.id ? t("Connexion…") : oauth[s.id]?.expired === true ? t("Reconnecter") : oauth[s.id]?.connected ? t("Connecté") : t("Connecter")}
              </button>
              {/* #540 : alternative au flux redirect quand il bloque (popup, erreur 1005, loopback injoignable) */}
              <button className="icon-btn" title={t("Coller un token Tidal (alternative à la redirection OAuth, #540)")}
                onClick={() => setTokenModal({ id: s.id, kind: "tidal" })}>
                <Icon name="key" size={18} />
              </button>
            </>
          )}
          {isScannableKind(s.kind) && (
            <button className="icon-btn" title={t("Scanner cette source")} disabled={scanningId !== null}
              onClick={() => scanSource(s)}>
              <Icon name="scan" size={18} className={scanningId === s.id ? "spin" : ""} />
            </button>
          )}
          <Switch checked={s.enabled} label={`activer ${s.name}`}
            className={s.enabled && st === "down" ? "down" : undefined}
            title={s.enabled && st === "down" ? `${t("Source en panne")} — ${health[s.id]?.detail ?? ""}` : undefined}
            onChange={async (v) => { try { await api.toggleSource(s.id, v); await refresh(); } catch (e) { say(String(e)); } }} />
          <button className="icon-btn" title={t("Tester la source")} disabled={probing === s.id}
            onClick={() => probe(s.id)}>
            {probing === s.id ? <Icon name="refresh" size={18} className="spin" /> : <Icon name="heart" size={18} />}
          </button>
          <button className="icon-btn" title="Modifier" onClick={() => setModal({ mode: "edit", source: s })}><Icon name="edit" size={18} /></button>
          <button className="icon-btn danger" title="Supprimer" onClick={async () => { try { await api.deleteSource(s.id); say(`Source « ${s.name} » supprimée`); await refresh(); } catch (e) { say(String(e)); } }}><Icon name="trash" size={18} /></button>
        </div>
        );
      })}

      {modal && <SourceModal source={modal.mode === "edit" ? modal.source : null} sources={sources} onClose={() => setModal(null)} refresh={refresh} say={say} onProbe={probe} />}
      {oauthModal && (
        <div className="modal-bg" onClick={() => setOauthModal(null)}>
          <div className="modal oauth-modal" onClick={(e) => e.stopPropagation()}>
            <div className="modal-head"><h2>{t("Connexion OAuth — onglet bloqué")}</h2></div>
            <p>{t("Le navigateur a bloqué l'ouverture de la page d'autorisation (about:blank). Ouvrez cette URL dans un onglet ou sur un autre appareil du réseau :")}</p>
            <input className="oauth-url" readOnly value={oauthModal.url} onFocus={(e) => e.target.select()} />
            <p className="muted">{t("Après validation, le compte revient automatiquement sur")} <code>{oauthModal.redirect}</code></p>
            <div className="modal-foot">
              <button className="btn ghost" onClick={() => setOauthModal(null)}>{t("Fermer")}</button>
              <button className="btn" onClick={() => { navigator.clipboard?.writeText(oauthModal.url); say(t("URL copiée dans le presse-papiers")); }}>{t("Copier l'URL")}</button>
            </div>
          </div>
        </div>
      )}
      {tokenModal && (
        <TokenModal sourceId={tokenModal.id} kind={tokenModal.kind} onClose={() => setTokenModal(null)}
          say={say} onSaved={async () => { await refresh(); await loadOauth(sources); }} />
      )}
    </div>
  );
}

/** #538/#540 — libellé du résultat d'un test de lecture (piste + format lisible). */
function formatTestResult(r: { track: string | null; format: unknown }): string {
  const f = r.format as { kind?: string; sample_rate?: number; bits?: number } | null;
  const fmt = f && f.kind === "pcm" && f.sample_rate ? `${f.bits ?? 16} bits / ${f.sample_rate / 1000} kHz` : "";
  return r.track
    ? t("Lecture OK — « {track} » ({format})", { track: r.track, format: fmt })
    : t("Lecture OK ({format})", { format: fmt });
}

/** Modale « Coller un token de session » — Qobuz (#289, pas d'OAuth public) et
 *  Tidal (#540, alternative au flux redirect quand il bloque). */
export function TokenModal({ sourceId, kind, onClose, say, onSaved }: { sourceId: string; kind: "qobuz" | "tidal"; onClose: () => void; say: (m: string) => void; onSaved: () => Promise<void> }) {
  const [token, setToken] = useState(""); // Qobuz user_auth_token / Tidal access_token
  const [refresh, setRefresh] = useState(""); // Tidal refresh_token (#540)
  const [appId, setAppId] = useState("");
  const [appSecret, setAppSecret] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      const body = kind === "tidal"
        ? { accessToken: token.trim(), ...(refresh.trim() ? { refreshToken: refresh.trim() } : {}) }
        : { userAuthToken: token.trim(), ...(appId.trim() ? { appId: appId.trim() } : {}), ...(appSecret.trim() ? { appSecret: appSecret.trim() } : {}) };
      const r = await api.oauthToken(sourceId, body);
      const label = kind === "tidal" ? t("Token enregistré — compte Tidal connecté") : t("Token enregistré — compte Qobuz connecté");
      say(r.user ? `${label} (${r.user})` : label);
      await onSaved();
      onClose();
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setError(msg);
      say(msg);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal oauth-modal" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head"><h2>{kind === "tidal" ? t("Coller un token de session Tidal") : t("Coller un token de session Qobuz")}</h2></div>
        {kind === "tidal" ? (
          <p className="muted">{t("Alternative à la redirection OAuth quand elle bloque (#540) : connectez-vous sur tidal.com, ouvrez les outils développeur (F12) → onglet Réseau, cliquez sur une requête api.tidal.com → en-tête « Authorization: Bearer … » → copiez l'access_token (et le refresh_token si présent, dans la réponse du point /token).")}</p>
        ) : (
          <p className="muted">{t("Qobuz ne propose pas de redirection OAuth aux applications tierces. Collez ici le user_auth_token de votre session play.qobuz.com : connectez-vous sur play.qobuz.com, ouvrez les outils développeur (F12) → onglet Réseau, rechargez la page, cliquez sur une requête api.json → en-tête de requête « X-User-Auth-Token » → copiez sa valeur.")}</p>
        )}
        <label>{kind === "tidal" ? t("Access token (Bearer)") : t("Token de session (X-User-Auth-Token)")}
          <textarea rows={3} value={token} onChange={(e) => setToken(e.target.value)} placeholder={kind === "tidal" ? "eyJ…" : "eyJ…"} autoComplete="off" />
        </label>
        {kind === "tidal" && (
          <label>{t("Refresh token (optionnel — renouvellement auto)")}
            <input type="password" value={refresh} onChange={(e) => setRefresh(e.target.value)} autoComplete="off" />
          </label>
        )}
        {kind === "qobuz" && (
          <>
            <label>{t("App ID (optionnel — celui du lecteur web par défaut)")}<input type="text" value={appId} onChange={(e) => setAppId(e.target.value)} autoComplete="off" /></label>
            <label>{t("App secret (optionnel)")}<input type="password" value={appSecret} onChange={(e) => setAppSecret(e.target.value)} autoComplete="off" /></label>
          </>
        )}
        <p className="muted">{t("Le token est validé auprès du service puis stocké uniquement en local (fichier 0600), jamais dans le dépôt ni dans config.toml.")}</p>
        {error && <p className="error">{error}</p>}
        <div className="modal-foot">
          <button className="btn ghost" onClick={onClose}>{t("Annuler")}</button>
          <button className="btn" disabled={busy || !token.trim()} onClick={submit}>{busy ? t("Vérification…") : t("Enregistrer le token")}</button>
        </div>
      </div>
    </div>
  );
}

export function SourceModal({ source, sources, onClose, refresh, say, onProbe }: { source: Source | null; sources: Source[]; onClose: () => void; refresh: () => Promise<void>; say: (m: string) => void; onProbe: (id: string) => void }) {
  const editing = source;
  const [tab, setTab] = useState<SourceKindTab>(editing ? (editing.kind as SourceKindTab) : "local");
  const [name, setName] = useState(editing?.name ?? "");
  const [path, setPath] = useState(String((editing as Record<string, unknown> | null)?.path ?? ""));
  const [host, setHost] = useState(String((editing as Record<string, unknown> | null)?.host ?? ""));
  const [share, setShare] = useState(String((editing as Record<string, unknown> | null)?.share ?? ""));
  const [user, setUser] = useState(String((editing as Record<string, unknown> | null)?.user ?? ""));
  const [password, setPassword] = useState("");
  const [basePath, setBasePath] = useState(String((editing as Record<string, unknown> | null)?.base_path ?? ""));
  const [url, setUrl] = useState(String((editing as Record<string, unknown> | null)?.url ?? (editing as Record<string, unknown> | null)?.base_url ?? ""));
  const [quality, setQuality] = useState(String((editing as Record<string, unknown> | null)?.quality ?? "hires"));
  // #316 — qualité yt-dlp de la source YouTube ("auto" = bestaudio, ou un itag)
  const [ytQuality, setYtQuality] = useState(String((editing as Record<string, unknown> | null)?.quality ?? "auto"));
  // #316 — search YouTube Music (audio tracks) instead of web search (mixes in Music Videos)
  const [ytMusicOnly, setYtMusicOnly] = useState((editing as Record<string, unknown> | null)?.music_only !== false);
  const [clientId, setClientId] = useState(String((editing as Record<string, unknown> | null)?.client_id ?? ""));
  const [qobuzToken, setQobuzToken] = useState(""); // #538 — token de session collé dès l'ajout
  const [qobuzAppId, setQobuzAppId] = useState(String((editing as Record<string, unknown> | null)?.app_id ?? ""));
  const [tidalToken, setTidalToken] = useState(""); // #540 — access_token collé dès l'ajout
  const [tidalRefresh, setTidalRefresh] = useState(""); // #540 — refresh_token (optionnel)
  const [mounts, setMounts] = useState<MountInfo[]>([]);
  const [detecting, setDetecting] = useState(false);
  const [inDevice, setInDevice] = useState(String((editing as Record<string, unknown> | null)?.device ?? ""));
  const [inDevices, setInDevices] = useState<InputDevice[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [fsOpen, setFsOpen] = useState(false); // explorateur de dossiers hôte (#151)
  const segRef = useRef<HTMLDivElement>(null);

  const uniqueId = (base: string) => {
    let id = base;
    let n = 2;
    while (sources.some((s) => s.id === id && s.id !== editing?.id)) { id = `${base}-${n}`; n += 1; }
    return id;
  };

  const build = (): Source | null => {
    if (!name.trim()) return null;
    const id = editing?.id ?? uniqueId(tab === "usb" ? `usb-${slugify(name)}` : slugify(name));
    switch (tab) {
      case "local": return path.trim() ? makeSource(id, name.trim(), "local", { path: path.trim() }) : null;
      case "usb": return path.trim() ? makeSource(id, name.trim(), "usb", { path: path.trim() }) : null;
      case "smb": return host.trim() && share.trim() ? makeSource(id, name.trim(), "smb", { host: host.trim(), share: share.trim(), user: user.trim(), password, base_path: basePath.trim() }) : null;
      case "radio": return url.trim() ? makeSource(id, name.trim(), "radio", { url: url.trim() }) : null;
      case "http": return makeSource(id, name.trim(), "http", { base_url: url.trim() || null });
      case "upnp": return url.trim() ? makeSource(id, name.trim(), "upnp", { url: url.trim() }) : null;
      case "qobuz": return makeSource(id, name.trim(), "qobuz", { user: user.trim(), password, quality, app_id: qobuzAppId.trim() || null }); // #538 app_id optionnel ; token collé ensuite via « Connecter » (#289)
      case "tidal": return makeSource(id, name.trim(), "tidal", { quality, client_id: clientId.trim() || null }); // #516
      case "linein": return makeSource(id, name.trim(), "linein", { device: inDevice || null });
      case "archive": return makeSource(id, name.trim(), "archive", {});
      case "deezer": return makeSource(id, name.trim(), "deezer", {});
      case "jamendo": return makeSource(id, name.trim(), "jamendo", { client_id: clientId.trim() || null });
      case "youtube": return makeSource(id, name.trim(), "youtube", { quality: ytQuality, music_only: ytMusicOnly }); // #316
    }
  };

  const submit = async () => {
    const src = build();
    if (!src) { setError("Champs obligatoires manquants"); say("Champs obligatoires manquants"); return; }
    setBusy(true);
    setError(null);
    try {
      if (editing) await api.updateSource(editing.id, src);
      else await api.addSource(src);
      say(editing ? `Source « ${src.name} » modifiée` : `Source « ${src.name} » ajoutée`);
      onProbe(src.id); // sonde immédiate après ajout OU édition : l'ancienne sonde (badge HS) ne doit pas survivre (#314)
      if (tab === "qobuz" && qobuzToken.trim()) {
        // #538 — token collé dès l'ajout : on le valide auprès de Qobuz, puis on teste la lecture
        const r = await api.oauthToken(src.id, { userAuthToken: qobuzToken.trim(), ...(qobuzAppId.trim() ? { appId: qobuzAppId.trim() } : {}) });
        say(r.user ? `${t("Token enregistré — compte Qobuz connecté")} (${r.user})` : t("Token enregistré — compte Qobuz connecté"));
        say(formatTestResult(await api.testSourcePlayback(src.id)));
      }
      if (tab === "tidal" && tidalToken.trim()) {
        // #540 — token collé dès l'ajout (flux OAuth bloquant) : validé auprès de Tidal, puis test de lecture
        const r = await api.oauthToken(src.id, { accessToken: tidalToken.trim(), ...(tidalRefresh.trim() ? { refreshToken: tidalRefresh.trim() } : {}) });
        say(r.user ? `${t("Token enregistré — compte Tidal connecté")} (${r.user})` : t("Token enregistré — compte Tidal connecté"));
        say(formatTestResult(await api.testSourcePlayback(src.id)));
      }
      onClose();
      await refresh();
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setError(msg); // visible dans la modale, pas seulement en toast (#146)
      say(msg);
    }
    finally { setBusy(false); }
  };

  const detect = async () => {
    setDetecting(true);
    try { setMounts(await api.usbDevices()); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setDetecting(false); }
  };

  const kinds: [SourceKindTab, string][] = [["local", "Dossier local"], ["usb", "USB"], ["smb", "NAS (SMB/CIFS)"], ["radio", "Radio"], ["http", "URL HTTP"], ["upnp", "UPnP/DLNA"], ["qobuz", "Qobuz"], ["tidal", "Tidal"], ["linein", "Line-in"], ["archive", "Internet Archive"], ["deezer", "Deezer (30 s)"], ["jamendo", "Jamendo (CC)"], ["youtube", "YouTube (yt-dlp)"]];

  useEffect(() => {
    if (tab === "linein") api.inputDevices().then(setInDevices).catch(() => {});
  }, [tab]);

  // Onglet actif toujours visible dans la rangée scrollable (#146).
  useEffect(() => {
    segRef.current?.querySelector(".seg-btn.active")?.scrollIntoView({ block: "nearest", inline: "center" });
  }, [tab]);

  return (
    <>
    <div className="modal-bg" onClick={onClose}>
      <div className="modal wide" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>{editing ? `Modifier « ${editing.name} »` : "Ajouter une source"}</h2>
          <button className="icon-btn" onClick={onClose}><Icon name="close" size={20} /></button>
        </div>

        <div className="seg" ref={segRef}>
          {kinds.map(([k, label]) => (
            <button key={k} className={`seg-btn ${tab === k ? "active" : ""}`} disabled={!!editing && editing.kind !== k} onClick={() => setTab(k)}>{label}</button>
          ))}
        </div>

        <div className="form-grid">
          <label>Nom / alias<input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder={tab === "smb" ? "musique" : "Ma musique"} /></label>
          {(tab === "local" || tab === "usb") && (
            <div className="span2 path-row">
              <label>Chemin du dossier<input type="text" value={path} onChange={(e) => setPath(e.target.value)} placeholder="C:\Musique · /mnt/nas/musique · E:\" /></label>
              <button type="button" className="btn ghost sm" onClick={() => setFsOpen(true)}><Icon name="folder" size={16} /> {t("Parcourir…")}</button>
            </div>
          )}
          {tab === "usb" && (
            <div className="span2">
              <button className="btn ghost sm" disabled={detecting} onClick={detect}><Icon name="usb" size={16} /> {detecting ? "Détection…" : "Détecter les disques USB"}</button>
              {mounts.length > 0 && (
                <div className="mounts">
                  {mounts.map((m) => (
                    <button key={m.path} className="mount-row" onClick={() => { setPath(m.path); setName((n) => n || m.label); }}>
                      <Icon name="usb" size={18} /> {m.label} <span className="meta">{m.path}</span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}
          {tab === "smb" && (
            <>
              <label>Adresse IP du NAS<input type="text" value={host} onChange={(e) => setHost(e.target.value)} placeholder="192.168.1.10" /></label>
              <label>Type de partage
                <select value="CIFS" disabled><option>CIFS (SMB)</option></select>
              </label>
              <label>Chemin (partage)<input type="text" value={share} onChange={(e) => setShare(e.target.value)} placeholder="music" /></label>
              <label>Nom d'utilisateur (facultatif)<input type="text" value={user} onChange={(e) => setUser(e.target.value)} placeholder="laisser vide = accès invité (guest)" /></label>
              <label>Mot de passe (facultatif)<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} placeholder="••••••" /></label>
              <details className="span2 adv">
                <summary><Icon name="chevron" size={16} /> Options avancées</summary>
                <label>Sous-dossier racine (facultatif)<input type="text" value={basePath} onChange={(e) => setBasePath(e.target.value)} placeholder="flac" /></label>
              </details>
            </>
          )}
          {(tab === "radio" || tab === "http") && (
            <label className="span2">URL{tab === "http" ? " (m3u/m3u8 ou fichier direct, facultatif)" : " du flux"}<input type="text" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://…" /></label>
          )}
          {tab === "archive" && (
            <div className="span2 meta">Catalogue audio gratuit d'archive.org (Internet Archive) — recherche, albums et lecture complète, sans compte ni clé.</div>
          )}
          {tab === "deezer" && (
            <div className="span2 meta">Extraits 30 s via l'API publique Deezer — recherche et top du chart jouables directement, sans compte ni clé.</div>
          )}
          {tab === "jamendo" && (
            <>
              <div className="span2 meta">Musique Creative Commons (Jamendo) — lecture complète, sans compte. Inscrivez-vous gratuitement sur developer.jamendo.com pour obtenir un client_id.</div>
              <label className="span2">client_id Jamendo<input type="text" value={clientId} onChange={(e) => setClientId(e.target.value)} placeholder="votre client_id (developer.jamendo.com)" /></label>
            </>
          )}
          {tab === "youtube" && (
            <>
              <div className="span2 meta">Recherche YouTube et lecture audio via le binaire <code>yt-dlp</code> (env <code>AURIS_YTDLP</code> ou PATH, ou « Télécharger » dans Réglages) — contenu public sans compte Google. Les « vidéos » listées sont lues en audio (on extrait la piste sonore).</div>
              <label className="span2 chk"><input type="checkbox" checked={ytMusicOnly} onChange={(e) => setYtMusicOnly(e.target.checked)} /> Rechercher sur YouTube Music (pistes audio, sans les « Music Video »)</label>
              <label className="span2">Qualité audio (format yt-dlp)
                <select value={ytQuality} onChange={(e) => setYtQuality(e.target.value)}>
                  <option value="auto">Automatique (meilleur audio)</option>
                  <option value="251">Opus 160 kbps (itag 251)</option>
                  <option value="140">AAC 128 kbps — m4a (itag 140)</option>
                  <option value="250">Opus 70 kbps (itag 250)</option>
                  <option value="249">Opus 50 kbps (itag 249)</option>
                </select>
              </label>
            </>
          )}
          {tab === "upnp" && (
            <label className="span2">URL de description du serveur UPnP/DLNA (ex. http://192.168.1.10:8200/desc.xml) — utile si la découverte SSDP est bloquée<input type="text" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="http://…/desc.xml" /></label>
          )}
          {tab === "linein" && (
            <>
              <label className="span2">Périphérique d'entrée (line-in, optique, HDMI eARC, boucle « ce que tu entends »…)
                <select value={inDevice} onChange={(e) => setInDevice(e.target.value)}>
                  <option value="">Entrée par défaut{` ★`}</option>
                  {inDevices.map((d) => <option key={d.name} value={d.name}>{d.name}{d.is_default ? " ★" : ""}</option>)}
                </select>
              </label>
              <div className="span2 meta">La source joue l'entrée en direct (badge « EN DIRECT »), en passthrough vers la sortie choisie. Sous Windows, utilisez une boucle (ex. « Stereo Mix » / VB-Cable) pour capturer la sortie du PC.</div>
            </>
          )}
          {tab === "qobuz" && (
            <>
              <label>Identifiant Qobuz (e-mail)<input type="text" value={user} onChange={(e) => setUser(e.target.value)} placeholder="prenom@exemple.com" /></label>
              <label>Mot de passe<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} placeholder="••••••" autoComplete="new-password" /></label>
              <label>Qualité de lecture
                <select value={quality} onChange={(e) => setQuality(e.target.value)}>
                  <option value="hires">Hi-Res (jusqu'à 24 bits / 192 kHz)</option>
                  <option value="flac">FLAC 16 bits / 44,1 kHz</option>
                  <option value="mp3">MP3 320 kbps</option>
                </select>
              </label>
              <label className="span2">{t("Token de session (optionnel — connexion et test de lecture à l'ajout)")}
                <input type="password" value={qobuzToken} onChange={(e) => setQobuzToken(e.target.value)} placeholder="X-User-Auth-Token (play.qobuz.com)" autoComplete="off" />
              </label>
              <label className="span2">{t("App ID (optionnel — celui du lecteur web par défaut)")}<input type="text" value={qobuzAppId} onChange={(e) => setQobuzAppId(e.target.value)} autoComplete="off" /></label>
              <div className="span2 meta">La lecture passe par l'API Qobuz avec votre compte ; les pistes sont résolues en URL signée à la lecture. La navigation (favoris, playlists, recherche) est disponible dans « Parcourir ». Sans mot de passe (compte Google) : laissez les identifiants vides et utilisez le bouton « Connecter » de la liste avec un token de session (#289). Si vous collez le token ici, il est validé à l'ajout et un test de lecture est lancé (#538).</div>
            </>
          )}
          {tab === "tidal" && (
            <>
              <label>Qualité de lecture
                <select value={quality} onChange={(e) => setQuality(e.target.value)}>
                  <option value="low">Basse (AAC 64 kbps)</option>
                  <option value="high">Haute (AAC 320 kbps)</option>
                  <option value="lossless">Lossless (FLAC 16 bits / 44,1 kHz)</option>
                  <option value="hires">Hi-Res lossless (FLAC 24 bits, MQA)</option>
                  <option value="auto">La plus haute possible (Dolby Atmos inclus si dispo)</option>
                </select>
              </label>
              <label className="span2">client_id Tidal<input type="text" value={clientId} onChange={(e) => setClientId(e.target.value)} placeholder="votre client_id (developer.tidal.com)" /></label>
              <label className="span2">{t("Access token Bearer (optionnel — connexion et test de lecture à l'ajout, #540)")}
                <input type="password" value={tidalToken} onChange={(e) => setTidalToken(e.target.value)} placeholder="Authorization: Bearer … (tidal.com)" autoComplete="off" />
              </label>
              <label className="span2">{t("Refresh token (optionnel — renouvellement auto)")}
                <input type="password" value={tidalRefresh} onChange={(e) => setTidalRefresh(e.target.value)} autoComplete="off" />
              </label>
              <div className="span2 meta">Créez une app gratuite sur developer.tidal.com et enregistrez-y la redirect_uri loopback « http://127.0.0.1:9095/callback » (sinon Tidal renvoie l'erreur 1005), puis collez ici son client_id. Connexion ensuite par redirection OAuth (comme Volumio) : cliquez sur « Connecter » sur la carte de la source et validez dans l'onglet du navigateur ouvert. Si la redirection bloque (popup, erreur 1005, port injoignable), collez plutôt l'access token Bearer ici ou via le bouton clé de la carte (#540) : il est validé à l'ajout et un test de lecture est lancé. La lecture passe par l'API Tidal avec votre compte ; favoris, playlists et recherche dans « Parcourir ».</div>
            </>
          )}
        </div>

        {error && <div className="form-error" role="alert">{error}</div>}
        <div className="modal-foot">
          <button className="btn ghost" onClick={onClose} disabled={busy}>Annuler</button>
          <button className="btn" disabled={busy || !build()} onClick={submit}>
            {busy
              ? <><Icon name="refresh" size={14} className="spin" /> {editing ? t("Enregistrement…") : t("Ajout en cours…")}</>
              : editing ? "Enregistrer les modifications" : "Ajouter la source"}
          </button>
        </div>
      </div>
    </div>
    {fsOpen && <FsPicker initial={path} onPick={(p) => { setPath(p); setFsOpen(false); }} onClose={() => setFsOpen(false)} say={say} />}
    </>
  );
}

// ---------- Réglages (menu façon Volumio Nova) ----------

