import { useCallback, useEffect, useState, type ReactNode } from "react";

import { api, type UpdateInfo } from "../api";
import { t } from "../i18n";
import { Icon } from "../Icon";
import { versionName } from "../text";
import { formatReleaseDate, parseReleaseNotes, type NotesBlock } from "../updatenotes";
import type { Say } from "./Toast";

export type UpdatePhase = "checking" | "ready" | "installing" | "installed" | "restarting";

/** Clé localStorage de l'avis de mise à jour ignoré pour une version (#496). */
const DISMISS_KEY = "auris:updateNotice.dismissed";

export function dismissedUpdateVersion(): string | null {
  try { return localStorage.getItem(DISMISS_KEY); } catch { return null; }
}

function dismissUpdateVersion(v: string): void {
  try { localStorage.setItem(DISMISS_KEY, v); } catch { /* stockage indisponible */ }
}

/** Rend les blocs de notes : les puces consécutives sont groupées en un <ul>. */
function renderBlocks(blocks: NotesBlock[]): ReactNode[] {
  const out: ReactNode[] = [];
  let i = 0;
  while (i < blocks.length) {
    const b = blocks[i];
    if (b.kind === "bullet") {
      const items: string[] = [];
      while (i < blocks.length && blocks[i].kind === "bullet") {
        items.push(blocks[i].text);
        i++;
      }
      out.push(<ul key={`u${i}`}>{items.map((x, j) => <li key={j}>{x}</li>)}</ul>);
    } else if (b.kind === "heading") {
      out.push(<h4 key={`h${i}`}>{b.text}</h4>);
      i++;
    } else {
      out.push(<p key={`p${i}`}>{b.text}</p>);
      i++;
    }
  }
  return out;
}

// #496 — modale de mise à jour façon Readest : « Avis de mise à jour » centré
// (logo harpe, versions, CTA « Télécharger et installer », « Journal des
// modifications » en liste). Partagé entre l'avis auto au démarrage (App,
// `auto` : « Plus tard » persiste par version) et le bouton de Réglages
// (`refreshOnOpen` : re-vérifie auprès de GitHub à l'ouverture).
export function UpdateModal({ initialInfo, initialPhase = "checking", refreshOnOpen = false, auto = false, onClose, onInstalled, onRestarted, say }: {
  initialInfo: UpdateInfo | null;
  initialPhase?: UpdatePhase;
  refreshOnOpen?: boolean;
  auto?: boolean;
  onClose: () => void;
  onInstalled?: (info: UpdateInfo) => void;
  onRestarted?: () => void;
  say: Say;
}) {
  const [phase, setPhase] = useState<UpdatePhase>(initialPhase);
  const [info, setInfo] = useState<UpdateInfo | null>(initialInfo);
  const [error, setError] = useState("");
  const [errFrom, setErrFrom] = useState<"check" | "install" | undefined>(undefined);

  const recheck = useCallback(async () => {
    setPhase("checking");
    setError("");
    try {
      const i = await api.updateCheck(true);
      setInfo(i);
      setPhase("ready");
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setErrFrom("check");
      setPhase("ready");
    }
  }, []);

  useEffect(() => {
    if (refreshOnOpen) void recheck();
    else setPhase("ready");
    // mount only
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const busy = phase === "checking" || phase === "installing" || phase === "restarting";
  const dismiss = useCallback(() => {
    if (auto && info?.latest_version) dismissUpdateVersion(info.latest_version); // #496 : 1x par version
    onClose();
  }, [auto, info, onClose]);

  const install = useCallback(async () => {
    setPhase("installing");
    try {
      const r = await api.updateInstall();
      if (r.updated) {
        const ni = r.info ?? info;
        if (ni) {
          setInfo(ni);
          onInstalled?.(ni);
        }
        setPhase("installed");
      } else {
        setError(r.error ?? t("Mise à jour indisponible"));
        setErrFrom("install");
        setPhase("ready");
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setErrFrom("install");
      setPhase("ready");
    }
  }, [info, onInstalled]);

  const restart = useCallback(async () => {
    setPhase("restarting");
    try {
      const r = await api.updateRestart();
      say(r.message ?? (r.ok ? t("Auris redémarré") : t("Redémarrage impossible")), r.ok ? undefined : "error");
      if (r.ok) {
        onRestarted?.();
        onClose();
      } else {
        setPhase("ready");
      }
    } catch (e) {
      say(e instanceof Error ? e.message : String(e), "error");
      setPhase("ready");
    }
  }, [say, onRestarted, onClose]);

  const checked = info && info.checked_at > 0 ? new Date(info.checked_at * 1000).toLocaleString() : "—";
  // #309: a failed check still returns HTTP 200 with the `error` field set — fall
  // back to it when the internal error state is empty.
  const err = error || info?.error || "";
  const errFromEff = err ? (errFrom ?? "check") : undefined;
  const avis = phase === "ready" && !err && !!info?.update_available;
  const blocks = info?.notes ? parseReleaseNotes(info.notes) : [];
  const pubDate = info?.published_at ? formatReleaseDate(info.published_at) : "";
  const latest = versionName(info?.latest_version || "?");
  const current = versionName(info?.current_version || "?");

  return (
    <div className="modal-bg" onClick={() => { if (!busy) dismiss(); }}>
      <div
        className={avis ? "modal upd-modal" : "modal"}
        style={avis ? undefined : { width: 460 }}
        role="dialog" aria-modal="true"
        aria-label={avis ? t("Avis de mise à jour") : t("Mise à jour Auris")}
        onClick={(e) => e.stopPropagation()}
      >
        {avis && info ? (
          <>
            <button className="icon-btn upd-close" aria-label={t("Fermer")} onClick={dismiss}><Icon name="close" size={20} /></button>
            <div className="upd-hero"><Icon name="harp" size={40} /></div>
            <h2 className="upd-title">{t("Avis de mise à jour")}</h2>
            <p className="upd-lead">
              <strong>{t("Auris {latest} est disponible (version installée : {current}).", { latest, current })}</strong>
            </p>
            <p className="upd-q">{t("Télécharger et installer maintenant ?")}</p>
            <button className="btn upd-cta" onClick={() => void install()}>
              <Icon name="download" size={16} /> {t("Télécharger et installer")}
            </button>
            {blocks.length > 0 && (
              <section className="upd-changelog" aria-label={t("Journal des modifications")}>
                <h3>{t("Journal des modifications")}</h3>
                <div className="upd-changelog-head">{latest}{pubDate ? ` (${pubDate})` : ""}</div>
                <div className="upd-changelog-body">{renderBlocks(blocks)}</div>
              </section>
            )}
            <div className="modal-foot">
              <button className="btn ghost" onClick={dismiss}>{t("Plus tard")}</button>
            </div>
          </>
        ) : (
          <>
            <div className="modal-head">
              <h2>{t("Mise à jour Auris")}</h2>
              <button className="icon-btn" aria-label={t("Fermer")} onClick={dismiss}><Icon name="close" size={20} /></button>
            </div>
            {phase === "checking" && <p className="dim">{t("Vérification des mises à jour…")}</p>}
            {phase === "installing" && (
              <>
                <p className="dim">{t("Téléchargement et installation de {v}…", { v: latest })}</p>
                <div className="upd-progress" role="progressbar" aria-label={t("Téléchargement et installation de {v}…", { v: latest })}><span /></div>
                <p className="upd-warn">{t("N'éteignez pas l'appareil pendant la mise à jour.")}</p>
              </>
            )}
            {phase === "restarting" && <p className="dim">{t("Redémarrage d’Auris…")}</p>}
            {phase === "installed" && (
              <>
                <p>{t("Version {v} installée — Voulez-vous redémarrer Auris maintenant ?", { v: latest })}</p>
                <p className="dim">{t("La page se reconnectera automatiquement après le redémarrage.")}</p>
              </>
            )}
            {phase === "ready" && err && (
              <p className="form-error">{errFromEff === "install"
                ? t("Installation impossible : {err}", { err })
                : t("Vérification impossible : {err}", { err })}</p>
            )}
            {phase === "ready" && !err && info && !info.update_available && (
              <p>{t("Déjà à jour — {current} (dernière : {latest} · canal {channel} · vérifiée le {date})", { current, latest, channel: info.channel ?? "stable", date: checked })}</p>
            )}
            <div className="modal-foot">
              {phase === "ready" && err && (
                <button className="btn ghost sm" onClick={() => void (errFromEff === "install" ? install() : recheck())}><Icon name="refresh" size={16} /> {t("Réessayer")}</button>
              )}
              {phase === "installed" && (
                <>
                  <button className="btn sm" onClick={() => void restart()}><Icon name="refresh" size={16} /> {t("Redémarrer maintenant")}</button>
                  <button className="btn ghost sm" onClick={dismiss}>{t("Plus tard")}</button>
                </>
              )}
              {!busy && phase !== "installed" && (
                <button className="btn ghost sm" onClick={dismiss}>{t("Fermer")}</button>
              )}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
