import { Icon } from "../Icon";
import { api, type ScanStatus, type Source, type SourceHealth, type SpotStatus } from "../api";
import { Switch } from "../components/Switch";
import { t } from "../i18n";
import { isScannableKind, kindIconName, kindLabel } from "../sources";
import { scanPct, scanPhaseKind } from "../scanProgress";
import { labelOf, statusOf } from "../sourcehealth";
import { useCallback, useEffect, useRef, useState } from "react";
import { SourceModal, formatTestResult } from "../components/SourceModal";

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
  // #737 — état Spotify Connect (librespot) pour les cartes source Spotify
  const [spotifyStatus, setSpotifyStatus] = useState<SpotStatus | null>(null);
  const [spotifyBusy, setSpotifyBusy] = useState(false);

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

  // #737 — polling de l'état Spotify Connect quand une source Spotify existe.
  const hasSpotifySource = sources.some((s) => s.kind === "spotify");
  useEffect(() => {
    if (!hasSpotifySource) { setSpotifyStatus(null); return; }
    let cancelled = false;
    const load = () => {
      api.spotifyStatus().then((st) => { if (!cancelled) setSpotifyStatus(st); }).catch(() => {});
    };
    load();
    // Poll unconditionally: librespot can start outside the card (boot
    // autostart #24) or crash — gating the reload on `running` would freeze
    // the card on a stale status.
    const iv = setInterval(load, 3000);
    return () => { cancelled = true; clearInterval(iv); };
  }, [hasSpotifySource]);

  const spotifyRun = async (label: string, fn: () => Promise<SpotStatus>) => {
    setSpotifyBusy(true);
    try { setSpotifyStatus(await fn()); say(`${label} OK`); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setSpotifyBusy(false); }
  };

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
      case "spotifyprobe": return "extraits 30 s · sans compte";
      case "spotify": {
        // #737 — résumé de la carte Spotify : enceinte + débit + état librespot
        const parts: string[] = [];
        if (r.device_name) parts.push(String(r.device_name));
        if (r.username) parts.push(String(r.username));
        else if (r.credentials_path) parts.push("credentials.json");
        parts.push(`${Number(r.bitrate ?? 320)} kbps`);
        if (spotifyStatus) {
          if (!spotifyStatus.available) parts.push("librespot introuvable");
          else if (spotifyStatus.running) parts.push(`en ligne (pid ${spotifyStatus.pid ?? "?"})`);
          else parts.push("arrêté");
        }
        return parts.join(" · ");
      }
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
          {s.kind === "spotify" && spotifyStatus && (
            <>
              {/* #737 — état librespot + boutons Démarrer/Arrêter sur la carte source */}
              <span className={`pill ${spotifyStatus.error ? "warn" : spotifyStatus.running ? "ok" : ""}`}
                title={spotifyStatus.error ?? (spotifyStatus.available ? `librespot ${spotifyStatus.version}` : "librespot introuvable — installez-le ou définissez AURIS_LIBRESPOT_BIN")}>
                {spotifyStatus.running ? t("En ligne") : spotifyStatus.available ? t("Arrêté") : t("Indisponible")}
              </span>
              <button className="btn sm" disabled={!s.enabled || !spotifyStatus.available || spotifyStatus.running || spotifyBusy}
                title={t("Démarrer librespot (Spotify Connect)")}
                onClick={() => spotifyRun(t("Démarrage"), () => api.spotifyStart())}>
                <Icon name="play" size={16} /> {t("Démarrer")}
              </button>
              <button className="btn danger sm" disabled={!spotifyStatus.running || spotifyBusy}
                title={t("Arrêter librespot")}
                onClick={() => spotifyRun(t("Arrêt"), () => api.spotifyStop())}>
                {t("Arrêter")}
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
