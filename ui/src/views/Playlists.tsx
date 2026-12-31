import { Icon } from "../Icon";
import { api, type Playlist, type SmartField, type SmartOp, type SmartRule, type SmartRules, type Track } from "../api";
import { EmptyState } from "../components/EmptyState";
import { TrackTable } from "../components/TrackTable";
import { t } from "../i18n";
import { type NowPlaying } from "../nowPlaying";
import { useCached, useSayError } from "../pageCache";
import { SMART_FIELDS, SMART_NUMERIC, SMART_OPS, smartRulesSummary } from "../smart";
import { usePlace } from "../usePlace";
import type { Say } from "../components/Toast";
import { useEffect, useState } from "react";

export function Playlists({ act, say, playAll, current }: { act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>; say: Say; playAll: (t: Track[]) => void; current?: NowPlaying | null }) {
  const pls = useCached(api.playlists).data ?? [];
  const [open, setOpen] = useState<string | null>(null);
  const opened = useCached(open === null ? null : api.playlist, open ?? "");
  // The list stays until the playlist is there, as for one that cannot be opened.
  const detail = opened.data;
  useSayError(say, opened);
  useEffect(() => { if (opened.error && !opened.data) setOpen(null); }, [opened.error, opened.data]);
  usePlace(detail ? "" : "playlists", pls.length > 0);
  const [modal, setModal] = useState<null | { mode: "new" } | { mode: "smart" } | { mode: "edit"; playlist: Playlist }>(null);

  if (detail) {
    // #1110: a smart playlist holds no songs of its own, so those on display go
    // with the end of the rules.
    const toNormal = () => {
      const { id, name } = detail.playlist;
      if (!window.confirm(t("Convertir « {name} » en liste normale ? Ses titres actuels sont gardés, mais ses règles seront perdues définitivement et elle ne se mettra plus à jour toute seule.", { name }))) return;
      act(async () => {
        await api.updatePlaylist(id, { rules: null, track_ids: detail.tracks.map((x) => x.id) });
        await api.playlist(id);
      }, t("« {name} » est maintenant une liste normale", { name }));
    };
    return (
      <div>
        <div className="toolbar" style={{ flexWrap: "wrap" }}>
          <button className="btn ghost sm" onClick={() => setOpen(null)}><Icon name="back" size={16} /> Retour</button>
          <div className="spacer" />
          <button className="btn sm" onClick={() => act(() => api.playPlaylist(detail.playlist.id))}><Icon name="play" size={14} filled /> Lire</button>
          {detail.playlist.rules && (
            <>
              <button className="btn ghost sm" onClick={() => setModal({ mode: "edit", playlist: detail.playlist })}><Icon name="edit" size={16} /> Modifier les règles</button>
              <button className="btn ghost sm" onClick={toNormal}><Icon name="playlist" size={16} /> {t("Convertir en liste normale")}</button>
            </>
          )}
          <button className="btn ghost sm" onClick={() => act(async () => { await api.deletePlaylist(detail.playlist.id); setOpen(null); }, "Liste supprimée")}><Icon name="trash" size={16} /> Supprimer</button>
          <button className="btn ghost sm" onClick={async () => {
            try {
              const sh = await api.createShare("playlist", detail.playlist.id);
              const url = api.shareUrl(sh.token);
              await navigator.clipboard?.writeText(url).catch(() => {});
              say(`Lien de partage copié : ${url}`);
            } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
          }}><Icon name="share" size={16} /> Partager</button>
        </div>
        <h1>{detail.playlist.name} {detail.playlist.rules && <span className="badge"><Icon name="sparkles" size={11} /> SMART</span>}</h1>
        {detail.playlist.rules && <p className="dim">{smartRulesSummary(detail.playlist.rules)}</p>}
        <TrackTable tracks={detail.tracks} current={current} playAll={playAll}
          onMove={detail.playlist.rules ? undefined : (from, to) => {
            const arr = [...detail.tracks];
            const [m] = arr.splice(from, 1);
            arr.splice(to, 0, m);
            act(async () => {
              await api.updatePlaylist(detail.playlist.id, { track_ids: arr.map((x) => x.id) });
              await api.playlist(detail.playlist.id);
            });
          }} />
        {modal && <PlaylistModal mode={modal.mode} playlist={modal.mode === "edit" ? modal.playlist : null} onClose={() => setModal(null)} say={say} />}
      </div>
    );
  }
  return (
    <div>
      <div className="toolbar">
        <div className="spacer" />
        <button className="btn ghost sm" onClick={() => setModal({ mode: "new" })}><Icon name="plus" size={16} /> Nouvelle liste</button>
        <button className="btn sm" onClick={() => setModal({ mode: "smart" })}><Icon name="sparkles" size={16} /> Smart playlist…</button>
      </div>
      {pls.length === 0 && <EmptyState icon="playlist" title={t("Aucune liste")} desc={t("Aucune liste — enregistrez la file d'attente pour en créer une.")} actions={<button className="btn" onClick={() => setModal({ mode: "new" })}><Icon name="plus" size={16} /> {t("Nouvelle liste")}</button>} />}
      <div className="grid">
        {pls.map((p) => (
          <div key={p.id} className="card" onClick={() => setOpen(p.id)}>
            <div className="cover"><Icon name={p.rules ? "sparkles" : "playlist"} size={44} /></div>
            <div className="t">{p.name} {p.rules && <span className="badge"><Icon name="sparkles" size={10} /> SMART</span>}</div>
            <div className="s">{p.track_count ?? p.track_ids.length} titre(s)</div>
          </div>
        ))}
      </div>
      {modal && <PlaylistModal mode={modal.mode} playlist={modal.mode === "edit" ? modal.playlist : null} onClose={() => setModal(null)} say={say} />}
    </div>
  );
}

/** Modale de création/édition de liste : statique ("new") ou smart (#98, "smart"/"edit"). */
export function PlaylistModal({ mode, playlist, onClose, say }: { mode: "new" | "smart" | "edit"; playlist: Playlist | null; onClose: () => void; say: Say }) {
  const isSmart = mode !== "new";
  const initialRules = playlist?.rules ?? null;
  const [name, setName] = useState(playlist?.name ?? "");
  const [matchAll, setMatchAll] = useState(initialRules?.match_all ?? true);
  const [rules, setRules] = useState<SmartRule[]>(initialRules?.rules ?? [{ field: "genre", op: "eq", value: "" }]);
  const [sortField, setSortField] = useState<SmartField | "">(initialRules?.sort?.field ?? "");
  const [sortDesc, setSortDesc] = useState(initialRules?.sort?.desc ?? false);
  const [limit, setLimit] = useState(initialRules?.limit != null ? String(initialRules.limit) : "");
  const [busy, setBusy] = useState(false);

  const initValue = (f: SmartField): string | number | boolean => (SMART_NUMERIC.includes(f) ? 0 : f === "has_cover" ? true : "");
  const setRule = (i: number, patch: Partial<SmartRule>) =>
    setRules((rs) => rs.map((r, j) => (j === i ? { ...r, ...patch } : r)));

  const submit = async () => {
    if (!name.trim()) { say(t("Nom requis"), "error"); return; }
    setBusy(true);
    try {
      if (!isSmart) {
        await api.addPlaylist(name.trim());
        say(t("Liste créée"));
      } else {
        const clean = rules
          .map((r) => ({ ...r, value: SMART_NUMERIC.includes(r.field) && typeof r.value === "string" && r.value.trim() !== "" ? Number(r.value) : r.value }))
          .filter((r) => !(typeof r.value === "string" && r.value.trim() === ""));
        if (clean.length === 0) { say(t("Ajoutez au moins une règle"), "error"); setBusy(false); return; }
        const sr: SmartRules = {
          match_all: matchAll,
          rules: clean,
          sort: sortField ? { field: sortField, desc: sortDesc } : null,
          limit: limit.trim() ? Math.max(1, parseInt(limit, 10) || 1) : null,
        };
        if (playlist) await api.updatePlaylist(playlist.id, { name: name.trim(), rules: sr });
        else await api.addPlaylist(name.trim(), undefined, undefined, sr);
        say(playlist ? t("Smart playlist modifiée") : t("Smart playlist créée"));
      }
      onClose();
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setBusy(false); }
  };

  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal wide" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>{mode === "edit" ? t("Modifier la smart playlist") : isSmart ? t("Nouvelle smart playlist") : t("Nouvelle liste")}</h2>
          <button className="icon-btn" onClick={onClose}><Icon name="close" size={20} /></button>
        </div>
        <label>{t("Nom")}
          <input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder={t("Ma smart playlist")} autoFocus />
        </label>
        {isSmart && (
          <>
            <div className="smart-rules-head">
              <span className="dim">{t("Correspondre à")}</span>
              <select value={matchAll ? "all" : "any"} onChange={(e) => setMatchAll(e.target.value === "all")}>
                <option value="all">{t("toutes les règles (ET)")}</option>
                <option value="any">{t("au moins une règle (OU)")}</option>
              </select>
            </div>
            {rules.map((r, i) => (
              <div className="smart-rule-row" key={i}>
                <select value={r.field} onChange={(e) => setRule(i, { field: e.target.value as SmartField, value: initValue(e.target.value as SmartField) })}>
                  {SMART_FIELDS.map(([k, label]) => <option key={k} value={k}>{t(label)}</option>)}
                </select>
                <select value={r.op} onChange={(e) => setRule(i, { op: e.target.value as SmartOp })}>
                  {SMART_OPS.map(([k, label]) => <option key={k} value={k}>{t(label)}</option>)}
                </select>
                {r.field === "has_cover" ? (
                  <select value={String(r.value)} onChange={(e) => setRule(i, { value: e.target.value === "true" })}>
                    <option value="true">{t("oui")}</option>
                    <option value="false">{t("non")}</option>
                  </select>
                ) : (
                  <input type="text" value={String(r.value)} inputMode={SMART_NUMERIC.includes(r.field) ? "numeric" : undefined}
                    placeholder={SMART_NUMERIC.includes(r.field) ? "0" : t("valeur…")}
                    onChange={(e) => setRule(i, { value: e.target.value })} />
                )}
                <button className="icon-btn danger" title={t("Retirer la règle")} onClick={() => setRules((rs) => rs.filter((_, j) => j !== i))}><Icon name="minus" size={16} /></button>
              </div>
            ))}
            <button className="btn ghost sm" onClick={() => setRules((rs) => [...rs, { field: "genre", op: "eq", value: "" }])}><Icon name="plus" size={14} /> {t("Ajouter une règle")}</button>
            <div className="smart-rule-row">
              <select value={sortField} onChange={(e) => setSortField(e.target.value as SmartField | "")}>
                <option value="">{t("Trier par… (défaut : bibliothèque)")}</option>
                {SMART_FIELDS.map(([k, label]) => <option key={k} value={k}>{t(label)}</option>)}
              </select>
              <select value={sortDesc ? "desc" : "asc"} onChange={(e) => setSortDesc(e.target.value === "desc")} disabled={!sortField}>
                <option value="asc">{t("croissant")}</option>
                <option value="desc">{t("décroissant")}</option>
              </select>
              <input type="text" value={limit} inputMode="numeric" placeholder={t("Limite (vide = tout)")} onChange={(e) => setLimit(e.target.value)} />
            </div>
          </>
        )}
        <div className="modal-foot">
          <button className="btn ghost" onClick={onClose}>{t("Annuler")}</button>
          <button className="btn" disabled={busy || !name.trim()} onClick={submit}>{busy ? "…" : isSmart ? t("Enregistrer") : t("Créer")}</button>
        </div>
      </div>
    </div>
  );
}

// ---------- Sources & réglages ----------

