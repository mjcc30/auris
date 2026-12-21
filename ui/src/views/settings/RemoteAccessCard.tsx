import { useCallback, useEffect, useState } from "react";
import { Icon } from "../../Icon";
import { api, type Settings } from "../../api";
import { t } from "../../i18n";
import {
  canRunActions,
  managedStatusLine,
  safeHttpsUrl,
  stateLabel,
  statePill,
  stepLabel,
  type RemoteAccess,
  type TailscaleStatus,
} from "../../remoteAccess";
import type { UpdateSettingsFn } from "./primitives";
import "../../remote-access.css";

/** Copies text; falls back to a hidden textarea where `navigator.clipboard` is missing (plain HTTP on the LAN). */
async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard) { await navigator.clipboard.writeText(text); return true; }
  } catch { /* fall through to the legacy path */ }
  const ta = document.createElement("textarea");
  ta.value = text;
  ta.setAttribute("readonly", "");
  ta.style.position = "fixed";
  ta.style.opacity = "0";
  document.body.appendChild(ta);
  ta.select();
  try { return document.execCommand("copy"); } catch { return false; } finally { document.body.removeChild(ta); }
}

/** Presentation only: state pill, managed binary block (#874), numbered steps
 *  with Copy, security block. The actions run on the server, triggered here. */
export function RemoteAccessPanel({ data, error, busy, behindTlsProxy, onRefresh, onCopy, onToggleProxy, onOpenToken,
  managed, canAct, actionBusy, loginUrl, actionOutput, onInstall, onUp, onServe }: {
  data: RemoteAccess | null;
  error: string | null;
  busy: boolean;
  behindTlsProxy: boolean;
  onRefresh: () => void;
  onCopy: (command: string) => void;
  onToggleProxy: (v: boolean) => void;
  onOpenToken: () => void;
  /** Status of the Tailscale binary Auris can use (#874), null while loading. */
  managed: TailscaleStatus | null;
  /** A Tailscale binary answers somewhere: the up/serve actions can run. */
  canAct: boolean;
  /** Action running right now ("" when idle). */
  actionBusy: "" | "install" | "up" | "serve";
  /** Headless login URL returned by the `up` action. */
  loginUrl: string | null;
  /** Output of the last failed `up`/`serve` action. */
  actionOutput: string | null;
  onInstall: () => void;
  onUp: () => void;
  onServe: () => void;
}) {
  const link = safeHttpsUrl(data?.url);
  const login = safeHttpsUrl(loginUrl);
  const acting = actionBusy !== "";
  return (
    <div className="remote-access">
      <p className="set-desc">
        {t("Ouvrir Auris depuis l'extérieur par Tailscale : HTTPS, réseau privé, rien n'est exposé sur Internet. Auris lit l'état de Tailscale et peut installer le binaire, connecter cette machine et publier Auris ; les commandes ci-dessous restent utilisables à la main.")}
      </p>
      <div className="ra-head">
        {data && <span className={`pill ${statePill(data.state)}`} role="status">{stateLabel(data.state)}</span>}
        {link && <a className="ra-url" href={link} target="_blank" rel="noopener noreferrer">{link}</a>}
        <button type="button" className="btn ghost sm ra-refresh" disabled={busy} onClick={onRefresh}>
          <Icon name="refresh" size={16} className={busy ? "spin" : ""} /> {t("Actualiser")}
        </button>
      </div>
      {!data && !error && <div className="empty">{t("Chargement…")}</div>}
      {error && <div className="ra-error" role="alert">{error}</div>}
      {managed && (
        <div className="ra-managed">
          <div className="ra-managed-status">
            <span className="set-label">{t("Tailscale (binaire géré par Auris)")}</span>
            <span className="set-desc">{managedStatusLine(managed)}</span>
          </div>
          <button type="button" className="btn ghost sm" disabled={acting} onClick={onInstall}>
            <Icon name="download" size={16} /> {actionBusy === "install" ? "…" : t("Installer Tailscale")}
          </button>
        </div>
      )}
      {managed && (
        <div className="ra-actions">
          <button type="button" className="btn sm" disabled={acting || !canAct} onClick={onUp}>
            {actionBusy === "up" ? "…" : t("Connecter au tailnet")}
          </button>
          <button type="button" className="btn sm" disabled={acting || !canAct} onClick={onServe}>
            {actionBusy === "serve" ? "…" : t("Publier en HTTPS")}
          </button>
        </div>
      )}
      {login && (
        <div className="ra-login" role="note">
          <p>{t("Ouvrez cette URL pour connecter cette machine, puis revenez ici et cliquez sur Actualiser :")}</p>
          <a className="ra-url" href={login} target="_blank" rel="noopener noreferrer">{login}</a>
        </div>
      )}
      {actionOutput && <pre className="ra-output">{actionOutput}</pre>}
      {data && (
        <ol className="ra-steps">
          {data.commands.map((c) => (
            <li key={c.id} className={c.done ? "done" : ""}>
              <input type="checkbox" checked={c.done} readOnly disabled aria-label={`${stepLabel(c.id)} — ${c.done ? t("fait") : t("à faire")}`} />
              <div className="ra-step-main">
                <div className="ra-step-label">{stepLabel(c.id)}</div>
                <code className="ra-cmd">{c.command}</code>
              </div>
              <button type="button" className="btn ghost sm" aria-label={`${t("Copier la commande")} : ${stepLabel(c.id)}`} onClick={() => onCopy(c.command)}>
                <Icon name="copy" size={16} /> {t("Copier")}
              </button>
            </li>
          ))}
        </ol>
      )}
      {data && (
        <div className="ra-security">
          <h3>{t("Sécurité")}</h3>
          {!data.security.token_configured && (
            <div className="ra-watch" role="note">
              <span className="pill warn">{t("À surveiller")}</span>
              <div>
                <p>{t("Aucun jeton d'accès n'est configuré : tout appareil de votre tailnet atteint l'API sans authentification.")}</p>
                <button type="button" className="btn sm" onClick={onOpenToken}>{t("Configurer le jeton d'accès")}</button>
              </div>
            </div>
          )}
          <p className="set-desc">{t("Tailscale Serve reste privé : n'utilisez jamais « tailscale funnel », qui publierait Auris sur Internet (Auris refuse ces requêtes).")}</p>
          <label className="ra-proxy">
            <input type="checkbox" checked={behindTlsProxy} onChange={(e) => onToggleProxy(e.target.checked)} />
            <span>
              <span className="set-label">{t("HTTPS terminé par un proxy (Tailscale serve)")}</span>
              <span className="set-desc">{t("Le cookie de connexion est alors toujours marqué Secure. Tailscale Serve envoie déjà l'en-tête X-Forwarded-Proto : à cocher seulement si votre proxy ne l'envoie pas, et jamais si vous ouvrez encore Auris en HTTP sur le réseau local (le navigateur refuserait le cookie).")}</span>
            </span>
          </label>
        </div>
      )}
    </div>
  );
}

/** Loads `GET /api/remote-access` when the section opens (it only mounts then). */
export function RemoteAccessCard({ settings, updateSettings, say, onOpenToken }: {
  settings: Settings;
  updateSettings: UpdateSettingsFn;
  say: (m: string) => void;
  onOpenToken: () => void;
}) {
  const [data, setData] = useState<RemoteAccess | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [managed, setManaged] = useState<TailscaleStatus | null>(null);
  const [actionBusy, setActionBusy] = useState<"" | "install" | "up" | "serve">("");
  const [loginUrl, setLoginUrl] = useState<string | null>(null);
  const [actionOutput, setActionOutput] = useState<string | null>(null);
  const load = useCallback(async () => {
    setBusy(true);
    try {
      const [ra, ts] = await Promise.all([api.remoteAccess(), api.remoteAccessTailscaleStatus()]);
      setData(ra);
      setManaged(ts);
      setError(null);
    } catch (e) { setError(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(false); }
  }, []);
  useEffect(() => { void load(); }, [load]);

  /** Installs the official static binaries after an explicit consent (#874, #865 pattern). */
  const install = async () => {
    if (!managed) return;
    const ok = window.confirm(t("Télécharger et installer Tailscale depuis pkgs.tailscale.com dans {p} ?", { p: managed.managed_path }));
    if (!ok) return;
    setActionBusy("install");
    setActionOutput(null);
    try {
      const r = await api.remoteAccessTailscaleInstall();
      if (r.installed) say(t("Tailscale {v} installé dans {p}", { v: r.version ?? r.release ?? "?", p: r.path ?? "" }));
      else say(r.error ?? t("Installation de Tailscale échouée"));
      await load();
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setActionBusy(""); }
  };

  /** Runs `tailscale up`; on a headless server the login URL comes back and is shown (#874). */
  const up = async () => {
    setActionBusy("up");
    setLoginUrl(null);
    setActionOutput(null);
    try {
      const r = await api.remoteAccessTailscaleUp();
      if (r.login_url) setLoginUrl(r.login_url);
      else if (r.ok) say(t("Machine connectée au tailnet"));
      else setActionOutput(r.error ?? r.output ?? t("Échec de la connexion au tailnet"));
      await load();
    } catch (e) { setActionOutput(e instanceof Error ? e.message : String(e)); }
    finally { setActionBusy(""); }
  };

  /** Runs `tailscale serve --bg --https=<port> http://127.0.0.1:<auris>` (#874). */
  const serve = async () => {
    setActionBusy("serve");
    setActionOutput(null);
    try {
      const r = await api.remoteAccessTailscaleServe();
      if (r.ok) say(t("Auris publié en HTTPS"));
      else setActionOutput(r.error ?? r.output ?? t("Échec de la publication HTTPS"));
      await load();
    } catch (e) { setActionOutput(e instanceof Error ? e.message : String(e)); }
    finally { setActionBusy(""); }
  };

  const behind = settings.system.behind_tls_proxy === true;
  return (
    <RemoteAccessPanel data={data} error={error} busy={busy} behindTlsProxy={behind}
      onRefresh={() => { void load(); }}
      onCopy={async (c) => say((await copyText(c)) ? t("Commande copiée dans le presse-papiers") : t("Copie impossible"))}
      onToggleProxy={async (v) => {
        await updateSettings((s) => ({ ...s, system: { ...s.system, behind_tls_proxy: v } }));
        void load();
      }}
      onOpenToken={onOpenToken}
      managed={managed} canAct={canRunActions(managed, data)} actionBusy={actionBusy}
      loginUrl={loginUrl} actionOutput={actionOutput}
      onInstall={() => { void install(); }} onUp={() => { void up(); }} onServe={() => { void serve(); }} />
  );
}
