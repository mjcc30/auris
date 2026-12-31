import { api } from "../api";
import { Icon } from "../Icon";
import { t } from "../i18n";
import { useState } from "react";

/** Écran de connexion quand un token d'accès est configuré (#97). */
export function LoginScreen({ onOk }: { onOk: () => void }) {
  const [token, setToken] = useState("");
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    if (!token.trim() || busy) return;
    setBusy(true);
    setErr("");
    try {
      await api.authLogin(token.trim());
      onOk();
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
      setBusy(false);
    }
  };
  return (
    <div className="modal-bg">
      <div className="modal" style={{ width: 380 }} onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2><Icon name="wave" size={22} /> auris</h2>
        </div>
        <p className="dim">{t("Cette instance est protégée par un token d'accès.")}</p>
        <label>{t("Token d'accès")}
          <input type="password" value={token} autoFocus autoComplete="current-password"
            onChange={(e) => setToken(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && submit()} />
        </label>
        {err && <p className="dim" style={{ color: "var(--err-ink, #ff6b6b)" }}>{err}</p>}
        <div className="modal-foot">
          <button className="btn" disabled={busy || !token.trim()} onClick={submit}>{busy ? "…" : t("Se connecter")}</button>
        </div>
      </div>
    </div>
  );
}
