import { useCallback, useEffect, useState } from "react";
import { Icon } from "../../Icon";
import { api, type Settings } from "../../api";
import { t } from "../../i18n";
import {
  safeHttpsUrl,
  stateLabel,
  statePill,
  stepLabel,
  type RemoteAccess,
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

/** Presentation only: state pill, numbered steps with Copy, security block. Nothing here runs a command. */
export function RemoteAccessPanel({ data, error, busy, behindTlsProxy, onRefresh, onCopy, onToggleProxy, onOpenToken }: {
  data: RemoteAccess | null;
  error: string | null;
  busy: boolean;
  behindTlsProxy: boolean;
  onRefresh: () => void;
  onCopy: (command: string) => void;
  onToggleProxy: (v: boolean) => void;
  onOpenToken: () => void;
}) {
  const link = safeHttpsUrl(data?.url);
  return (
    <div className="remote-access">
      <p className="set-desc">
        {t("Ouvrir Auris depuis l'extérieur par Tailscale : HTTPS, réseau privé, rien n'est exposé sur Internet. Auris lit l'état de Tailscale ; les commandes ci-dessous, c'est vous qui les lancez sur cette machine.")}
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
  const load = useCallback(async () => {
    setBusy(true);
    try { setData(await api.remoteAccess()); setError(null); }
    catch (e) { setError(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(false); }
  }, []);
  useEffect(() => { void load(); }, [load]);

  const behind = settings.system.behind_tls_proxy === true;
  return (
    <RemoteAccessPanel data={data} error={error} busy={busy} behindTlsProxy={behind}
      onRefresh={() => { void load(); }}
      onCopy={async (c) => say((await copyText(c)) ? t("Commande copiée dans le presse-papiers") : t("Copie impossible"))}
      onToggleProxy={async (v) => {
        await updateSettings((s) => ({ ...s, system: { ...s.system, behind_tls_proxy: v } }));
        void load();
      }}
      onOpenToken={onOpenToken} />
  );
}
