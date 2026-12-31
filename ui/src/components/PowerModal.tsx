import { useState } from "react";

import { api } from "../api";
import { t } from "../i18n";
import { Icon } from "../Icon";
import type { Say } from "./Toast";

type PowerActionKind = "service" | "reboot" | "shutdown";

/** Runs a power action, returning the success toast or throwing an actionable error. */
export async function runPowerRequest(
  kind: PowerActionKind,
  client: Pick<typeof api, "updateRestart" | "reboot" | "shutdown"> = api,
): Promise<string> {
  if (kind === "service") {
    const r = await client.updateRestart();
    if (!r.ok) {
      throw new Error(r.message || t("Redémarrage impossible"));
    }
    return r.message || t("Auris redémarré");
  }
  if (kind === "reboot") {
    await client.reboot();
    return t("Redémarrage de l'appareil demandé");
  }
  await client.shutdown();
  return t("Extinction de l'appareil demandée");
}

/** Nova-style power options modal (#436, #771): restart Auris service vs host power. */
export function PowerModal({ onClose, say }: { onClose: () => void; say: Say }) {
  const [busy, setBusy] = useState<PowerActionKind | "">("");
  const [error, setError] = useState("");
  const run = async (kind: PowerActionKind) => {
    if (busy) return;
    setBusy(kind);
    setError("");
    try {
      const msg = await runPowerRequest(kind);
      say(msg);
      onClose();
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setError(msg);
      say(msg, "error");
    } finally {
      setBusy("");
    }
  };
  return (
    <div className="modal-bg" onClick={() => { if (!busy) onClose(); }}>
      <div
        className="modal"
        style={{ width: 400 }}
        role="dialog"
        aria-modal="true"
        aria-label={t("Options d'alimentation")}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-head">
          <h2><Icon name="power" size={20} /> {t("Options d'alimentation")}</h2>
        </div>
        <p className="dim">{t("Redémarrer le service Auris, ou redémarrer / éteindre l'appareil hôte.")}</p>
        {error && <p className="form-error" role="alert">{error}</p>}
        <div className="modal-foot">
          <button className="btn ghost" disabled={busy !== ""} onClick={() => void run("service")}>
            {busy === "service" ? "…" : t("Redémarrer Auris")}
          </button>
          <button className="btn ghost" disabled={busy !== ""} onClick={() => void run("reboot")}>
            {busy === "reboot" ? "…" : t("Redémarrer l'appareil")}
          </button>
          <button className="btn ghost" onClick={onClose} disabled={busy !== ""}>
            {t("Annuler")}
          </button>
          <button className="btn danger" disabled={busy !== ""} onClick={() => void run("shutdown")}>
            {busy === "shutdown" ? "…" : t("Éteindre l'appareil")}
          </button>
        </div>
      </div>
    </div>
  );
}
