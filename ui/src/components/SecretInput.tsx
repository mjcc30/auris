import { useState, type CSSProperties } from "react";
import { t } from "../i18n";

/**
 * Masked secret input (#590): never echoes a stored secret in clear text,
 * keeps an isolated local draft while typing (preventing keystroke clobbering),
 * commits on blur/Enter, and provides an explicit Remove button to clear it.
 */
export function SecretInput({
  value,
  placeholder,
  ariaLabel,
  style,
  trim = false,
  onSave,
}: {
  value: string | null | undefined;
  placeholder: string;
  ariaLabel?: string;
  style?: CSSProperties;
  trim?: boolean;
  onSave: (next: string) => void | Promise<void>;
}) {
  const [draft, setDraft] = useState("");
  const isSet = Boolean(value && value.trim() !== "");

  const commit = () => {
    const next = trim ? draft.trim() : draft;
    if (!next) return;
    setDraft("");
    void onSave(next);
  };

  return (
    <span style={{ display: "inline-flex", gap: 6, alignItems: "center" }}>
      <input
        type="password"
        autoComplete="new-password"
        aria-label={ariaLabel}
        value={draft}
        placeholder={isSet ? `${placeholder} (${t("enregistré")})` : placeholder}
        style={style}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            commit();
          }
        }}
      />
      {isSet && (
        <button
          type="button"
          className="btn ghost sm"
          onClick={() => {
            setDraft("");
            void onSave("");
          }}
        >
          {t("Retirer")}
        </button>
      )}
    </span>
  );
}
