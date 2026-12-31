import { useState } from "react";
import { Icon } from "../Icon";
import { api, fmtBytes, type BrowseEntry } from "../api";
import { t } from "../i18n";
import type { Say } from "./Toast";

/// #665: header buttons of an archive.org item in Browse. `tracks` is the listed
/// (format-filtered) content of the item: one download job per track.
export function ArchiveItemActions({ identifier, tracks, say }: { identifier: string; tracks: BrowseEntry[]; say: Say }) {
  const [busy, setBusy] = useState(false);

  const download = async () => {
    const size = fmtBytes(tracks.reduce((sum, e) => sum + (e.size ?? 0), 0));
    if (!window.confirm(t("Télécharger {n} pistes ({size}) dans Auris ?", { n: tracks.length, size }))) return;
    setBusy(true);
    const errors: string[] = [];
    for (const e of tracks) {
      try { await api.downloadEnqueue(e.uri); }
      catch (err) { errors.push(err instanceof Error ? err.message : String(err)); }
    }
    setBusy(false);
    say(errors.length
      ? t("{n} pistes refusées : {error}", { n: errors.length, error: errors[0] })
      : t("{n} pistes ajoutées aux téléchargements", { n: tracks.length }), errors.length ? "error" : undefined);
  };

  const open = t("Ouvrir dans archive.org");
  const save = t("Télécharger l'album dans Auris");
  return (
    <>
      <a className="icon-btn" href={`https://archive.org/details/${encodeURIComponent(identifier)}`} target="_blank" rel="noopener noreferrer" aria-label={open} title={open}><Icon name="globe" size={16} /></a>
      <button className="icon-btn" aria-label={save} title={save} disabled={busy || tracks.length === 0} onClick={() => void download()}><Icon name="download" size={16} /></button>
    </>
  );
}
