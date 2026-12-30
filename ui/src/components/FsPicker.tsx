// Explorateur de dossiers de la machine hôte (#151) : modale « Parcourir… »
// de l'ajout de source local/USB, branchée sur GET /api/fs/browse.

import { useCallback, useEffect, useState } from "react";

import { api, type FsBrowse } from "../api";
import { Icon } from "../Icon";
import { t } from "../i18n";
import type { Say } from "./Toast";

export function FsPicker({ initial, onPick, onClose, say }: { initial: string; onPick: (p: string) => void; onClose: () => void; say: Say }) {
  const [cur, setCur] = useState(initial);
  const [input, setInput] = useState(initial);
  const [data, setData] = useState<FsBrowse | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (p: string, allowFallback = true) => {
    setLoading(true);
    setError(null);
    try {
      const d = await api.fsBrowse(p);
      setData(d);
      setCur(d.path);
      setInput(d.path);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setError(msg);
      say(msg, "error");
      // Chemin initial invalide (ex. édition d'une source) : retombe sur les racines.
      if (p && allowFallback) await load("", false);
    } finally {
      setLoading(false);
    }
  }, [say]);

  useEffect(() => { void load(initial); }, [load, initial]);

  const go = (p: string) => { setInput(p); void load(p); };

  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal wide" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>{t("Parcourir les dossiers")}</h2>
          <button className="icon-btn" onClick={onClose} title={t("Fermer")} aria-label={t("Fermer")}><Icon name="close" size={20} /></button>
        </div>

        <div className="fs-toolbar">
          <button className="btn ghost sm" disabled={!data?.parent} onClick={() => data?.parent && go(data.parent)} title={t("Dossier parent")}>
            <Icon name="back" size={16} /> {t("Haut")}
          </button>
          <button className="btn ghost sm" onClick={() => go("")} title={t("Racines")}>
            <Icon name="home" size={16} /> {t("Racines")}
          </button>
          <input
            type="text"
            className="fs-path"
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter") go(input.trim()); }}
            placeholder="/mnt/nas/musique"
            aria-label={t("Chemin du dossier")}
          />
          <button className="icon-btn" onClick={() => go(input.trim())} title={t("Actualiser")}><Icon name="refresh" size={16} /></button>
        </div>

        {error && <div className="form-error" role="alert">{error}</div>}

        <div className="mounts fs-list">
          {!data && !error && <div className="meta">{t("Chargement…")}</div>}
          {data?.dirs.map((d) => (
            <button key={d.path} className="mount-row" onClick={() => go(d.path)}>
              <Icon name="folder" size={18} /> {d.name} <span className="meta">{d.path}</span>
            </button>
          ))}
          {data && data.dirs.length === 0 && !loading && <div className="meta">{t("Dossier vide")}</div>}
          {data?.truncated && <div className="meta">{t("Liste tronquée (500 dossiers max)")}</div>}
        </div>

        <div className="modal-foot">
          <button className="btn ghost" onClick={onClose}>{t("Annuler")}</button>
          <button className="btn" disabled={!cur || loading} onClick={() => onPick(cur)}>
            <Icon name="folder" size={16} /> {t("Choisir ce dossier")}
          </button>
        </div>
      </div>
    </div>
  );
}
