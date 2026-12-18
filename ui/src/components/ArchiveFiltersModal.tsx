import { useState } from "react";

import { ARCHIVE_COLLECTIONS, ARCHIVE_FORMATS, ARCHIVE_SORTS, ARCHIVE_SORT_LABEL, NO_ARCHIVE_FILTERS, type ArchiveFilters } from "../archiveFilters";
import { Icon } from "../Icon";
import { t } from "../i18n";

/// #755: archive.org search filters, edited on a draft and applied together
/// (same modal as the smart playlists).
export function ArchiveFiltersModal({ initial, onApply, onClose }: {
  initial: ArchiveFilters;
  onApply: (f: ArchiveFilters) => void;
  onClose: () => void;
}) {
  const [f, setF] = useState(initial);
  const set = (p: Partial<ArchiveFilters>) => setF((x) => ({ ...x, ...p }));
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>{t("Filtres archive.org")}</h2>
          <button className="icon-btn" aria-label={t("Fermer")} onClick={onClose}><Icon name="close" size={20} /></button>
        </div>
        <label>{t("Collection :")}
          <select value={f.collection} onChange={(e) => set({ collection: e.target.value })}>
            <option value="">{t("Toutes les collections")}</option>
            {ARCHIVE_COLLECTIONS.map((c) => <option key={c} value={c}>{c}</option>)}
          </select>
        </label>
        <label>{t("Année :")}
          <div className="smart-rule-row">
            <input type="text" inputMode="numeric" aria-label={t("Année de début")} placeholder={t("de")} value={f.yearFrom} onChange={(e) => set({ yearFrom: e.target.value })} />
            <input type="text" inputMode="numeric" aria-label={t("Année de fin")} placeholder={t("à")} value={f.yearTo} onChange={(e) => set({ yearTo: e.target.value })} />
          </div>
        </label>
        <label>{t("Créateur :")}
          <input type="text" value={f.creator} onChange={(e) => set({ creator: e.target.value })} />
        </label>
        <label>{t("Format de fichier :")}
          <select value={f.format} onChange={(e) => set({ format: e.target.value })}>
            <option value="">{t("Tous formats")}</option>
            {ARCHIVE_FORMATS.map((x) => <option key={x} value={x}>{x.toUpperCase()}</option>)}
          </select>
        </label>
        <label>{t("Tri archive.org :")}
          <select value={f.sort} onChange={(e) => set({ sort: e.target.value })}>
            {ARCHIVE_SORTS.map((s) => <option key={s} value={s}>{t(ARCHIVE_SORT_LABEL[s])}</option>)}
          </select>
        </label>
        <div className="modal-foot">
          <button className="btn ghost" onClick={onClose}>{t("Annuler")}</button>
          <button className="btn ghost" onClick={() => setF(NO_ARCHIVE_FILTERS)}>{t("Réinitialiser les filtres")}</button>
          <button className="btn" onClick={() => onApply(f)}>{t("Appliquer")}</button>
        </div>
      </div>
    </div>
  );
}
