import { useState } from "react";

import { api } from "../api";
import { t } from "../i18n";
import { Icon } from "../Icon";

/** Nova-style power options modal (#436): restart or shut down. */
export function PowerModal({ onClose, say }: { onClose: () => void; say: (m: string) => void }) {
  const [busy, setBusy] = useState("");
  const run = async (label: "Redémarrer" | "Éteindre", fn: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(label);
    try {
      await fn();
      say(label === "Redémarrer" ? t("Redémarrage demandé") : t("Extinction demandée"));
      onClose();
    } catch (e) {
      say(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy("");
    }
  };
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal" style={{ width: 380 }} onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2><Icon name="power" size={20} /> {t("Options d'alimentation")}</h2>
        </div>
        <p className="dim">{t("Alimentation — redémarrer ou éteindre Auris")}</p>
        <div className="modal-foot">
          <button className="btn ghost" onClick={onClose} disabled={busy !== ""}>{t("Annuler")}</button>
          <button className="btn ghost" disabled={busy !== ""} onClick={() => void run("Redémarrer", () => api.reboot())}>{busy === "Redémarrer" ? "…" : t("Redémarrer")}</button>
          <button className="btn danger" disabled={busy !== ""} onClick={() => void run("Éteindre", () => api.shutdown())}>{busy === "Éteindre" ? "…" : t("Éteindre")}</button>
        </div>
      </div>
    </div>
  );
}
