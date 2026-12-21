import { useCallback, useEffect, useState } from "react";
import { Icon } from "../../Icon";
import { api, type Settings } from "../../api";
import { t } from "../../i18n";
import {
  canRunActions,
  managedStatusLine,
  safeHttpsUrl,
  displayState,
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

/** Headless-login status poll (#880): every 3 s, at most 100 ticks (~5 min). */
const LOGIN_POLL_MS = 3000;
const LOGIN_POLL_MAX_TICKS = 100;

/** Presentation only: state pill, managed binary block (#874), numbered steps
 *  with Copy, security block. The actions run on the server, triggered here. */
export function RemoteAccessPanel({ data, error, busy, behindTlsProxy, onRefresh, onCopy, onToggleProxy, onOpenToken,
  managed, canAct, actionBusy, loginUrl, actionOutput, onInstall, onConfigure }: {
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
  actionBusy: "" | "install" | "configure";
  /** Headless login URL returned by the `up` action. */
  loginUrl: string | null;
  /** Output of the last failed `up`/`serve` action. */
  actionOutput: string | null;
  onInstall: () => void;
  /** Single flow: `tailscale up` then `tailscale serve` (#880). */
  onConfigure: () => void;
}) {
  const link = safeHttpsUrl(data?.url);
  const login = safeHttpsUrl(loginUrl);
  const acting = actionBusy !== "";
  const shown = data ? displayState(data.state, managed) : null;
  const configured = data?.state === "ready";
  return (
    <div className="remote-access">
      <p className="set-desc">
        {t("Ouvrir Auris depuis l'extérieur par Tailscale : HTTPS, réseau privé, rien n'est exposé sur Internet. Auris lit l'état de Tailscale et peut installer le binaire, connecter cette machine et publier Auris ; les commandes ci-dessous restent utilisables à la main.")}
      </p>
      <div className="ra-head">
        {data && shown && <span className={`pill ${statePill(shown)}`} role="status">{stateLabel(shown)}</span>}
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
          <button type="button" className="btn primary" disabled={acting || !canAct || configured} onClick={onConfigure}>
            {acting && actionBusy !== "install" ? "…" : configured ? t("Tailscale configuré") : t("Configurer Tailscale")}
          </button>
        </div>
      )}
      {login && (
        <div className="ra-login" role="note">
          <p>{t("Ouvrez cette URL pour connecter cette machine : la publication HTTPS suivra automatiquement une fois la connexion faite.")}</p>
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
  const [actionBusy, setActionBusy] = useState<"" | "install" | "configure">("");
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

  /** `tailscale serve` step of the flow; true when Auris ends up published (#880). */
  const publish = async (): Promise<boolean> => {
    const r = await api.remoteAccessTailscaleServe();
    if (r.ok) { say(t("Auris publié en HTTPS")); return true; }
    setActionOutput(r.error ?? r.output ?? t("Échec de la publication HTTPS"));
    return false;
  };

  /** One-click flow (#880): `tailscale up`, then `tailscale serve`.
   *  Chosen chaining: serve runs right after an `up` that succeeds (already
   *  authenticated). On a headless machine `up` returns a login URL: it is
   *  shown, the status is polled, and serve starts as soon as the status
   *  leaves "stopped". Clicking Configure again retries from the start, and
   *  `up` / `serve` are idempotent, so an already configured step is a no-op. */
  const configure = async () => {
    setActionBusy("configure");
    setLoginUrl(null);
    setActionOutput(null);
    try {
      const r = await api.remoteAccessTailscaleUp();
      if (r.login_url) { setLoginUrl(r.login_url); await load(); return; }
      if (!r.ok) { setActionOutput(r.error ?? r.output ?? t("Échec de la connexion au tailnet")); return; }
      await publish();
      await load();
    } catch (e) { setActionOutput(e instanceof Error ? e.message : String(e)); }
    finally { setActionBusy(""); }
  };

  // Waiting for the headless login: poll the status, then run serve once authenticated.
  const waitingLogin = loginUrl !== null;
  const state = data?.state;
  useEffect(() => {
    if (!waitingLogin) return;
    if (state === "not_published" || state === "ready") {
      setLoginUrl(null);
      if (state === "not_published") {
        setActionBusy("configure");
        void publish().catch((e) => setActionOutput(e instanceof Error ? e.message : String(e)))
          .then(() => load()).finally(() => setActionBusy(""));
      }
      return;
    }
    // Bounded: after ~5 min the poll stops; the login URL and Actualiser stay available.
    let ticks = 0;
    const id = window.setInterval(() => {
      if (++ticks > LOGIN_POLL_MAX_TICKS) { window.clearInterval(id); return; }
      void load();
    }, LOGIN_POLL_MS);
    return () => window.clearInterval(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [waitingLogin, state, load]);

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
      onInstall={() => { void install(); }} onConfigure={() => { void configure(); }} />
  );
}
