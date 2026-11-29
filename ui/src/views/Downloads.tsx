import { useEffect, useState } from "react";

import { api, fmtBytes, type DownloadJob, type DownloadJobStatus } from "../api";

import { Icon } from "../Icon";

import { t } from "../i18n";

const STATUS_LABEL: Record<DownloadJobStatus, string> = {
  queued: "En attente",
  active: "Téléchargement…",
  paused: "En pause",
  done: "Terminé",
  error: "Erreur",
  cancelled: "Annulé",
};

/** Vue « Téléchargements » (#116) : jobs hors-ligne, progression en polling 2 s. */
export function Downloads({ act }: { act: (fn: () => Promise<unknown>, ok?: string) => Promise<void> }) {
  const [jobs, setJobs] = useState<DownloadJob[] | null>(null);

  useEffect(() => {
    let dead = false;
    const load = async () => {
      try {
        const r = await api.downloads();
        if (!dead) setJobs(r.jobs);
      } catch { /* backend indisponible pour l'instant */ }
    };
    load();
    const iv = setInterval(load, 2000);
    return () => { dead = true; clearInterval(iv); };
  }, []);

  return (
    <div>
      {jobs === null && <div className="empty">{t("Chargement…")}</div>}
      {jobs !== null && jobs.length === 0 && (
        <div className="empty">{t("Aucun téléchargement. Depuis le menu ⋮ d'un morceau en ligne, choisissez « Télécharger hors-ligne ».")}</div>
      )}
      {jobs !== null && jobs.length > 0 && (
        <table className="tracks">
          <thead><tr><th>Titre</th><th className="hide-sm">Artiste</th><th className="hide-sm">Fichier</th><th>Progression</th><th>Statut</th><th></th></tr></thead>
          <tbody>
            {jobs.map((j) => (
              <tr key={j.id}>
                <td>{j.title}</td>
                <td className="hide-sm">{j.artist}</td>
                <td className="hide-sm"><code>{j.file_name}</code></td>
                <td style={{ minWidth: 180 }}>
                  {j.status === "active" || j.status === "paused" || j.status === "queued" ? (
                    <>
                      <div className="rip-progress"><div className="rip-progress-fill" style={{ width: `${Math.min(100, j.progress ?? 0)}%` }} /></div>
                      <span className="badge" style={{ marginLeft: 8 }}>{j.progress != null ? `${Math.round(j.progress)} %` : t("Taille inconnue")}</span>
                    </>
                  ) : (
                    <span className="dim">
                      {j.total_bytes != null ? `${fmtBytes(j.done_bytes)} / ${fmtBytes(j.total_bytes)}` : ""}
                      {j.error ? ` — ${j.error}` : ""}
                    </span>
                  )}
                </td>
                <td><span className="badge">{t(STATUS_LABEL[j.status])}</span></td>
                <td className="num">
                  {(j.status === "active" || j.status === "queued") && (
                    <>
                      <button className="icon-btn" title={t("Mettre en pause")} onClick={() => act(() => api.downloadAction(j.id, "pause"))}><Icon name="pause" size={16} /></button>
                      <button className="icon-btn" title={t("Annuler")} onClick={() => act(() => api.downloadAction(j.id, "cancel"))}><Icon name="close" size={16} /></button>
                    </>
                  )}
                  {j.status === "paused" && (
                    <>
                      <button className="icon-btn" title={t("Reprendre")} onClick={() => act(() => api.downloadAction(j.id, "resume"))}><Icon name="play" size={16} filled /></button>
                      <button className="icon-btn" title={t("Annuler")} onClick={() => act(() => api.downloadAction(j.id, "cancel"))}><Icon name="close" size={16} /></button>
                    </>
                  )}
                  {j.status === "error" && (
                    <button className="icon-btn" title={t("Réessayer")} onClick={() => act(() => api.downloadAction(j.id, "retry"))}><Icon name="refresh" size={16} /></button>
                  )}
                  {j.status !== "active" && j.status !== "queued" && (
                    <button className="icon-btn" title={t("Supprimer")} onClick={() => act(() => api.downloadDelete(j.id))}><Icon name="trash" size={16} /></button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}
