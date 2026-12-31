import { useCallback, useEffect, useId, useRef, useState } from "react";
import { Icon } from "../../Icon";
import { api, fmtBytes, fmtMix, type DopStatus, type NetInterface, type Settings, type StreamCacheInfo } from "../../api";
import { Switch } from "../../components/Switch";
import { t } from "../../i18n";
import type { Say } from "../../components/Toast";

export type ShowFn = (label: string, desc?: string) => boolean;
export type UpdateSettingsFn = (patch: (s: Settings) => Settings, ok?: string) => Promise<void>;
export type SettingsSection = {
  icon: string;
  title: string;
  badge?: React.ReactNode;
  rows: React.ReactNode[];
};

export function SetRow({ label, desc, id, children }: { label: string; desc?: React.ReactNode; id?: string; children: React.ReactNode }) {
  const labelId = useId();
  const ctrlRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // a11y #216: associate label with the first form control (select, input, textarea)
    const el = ctrlRef.current?.querySelector("select, input, textarea");
    if (el && !el.getAttribute("aria-label") && !el.getAttribute("aria-labelledby")) {
      el.setAttribute("aria-labelledby", labelId);
    }
  });
  return (
    <div className="set-row" id={id}>
      <div className="set-main">
        <div className="set-label" id={labelId}>{label}</div>
        {desc && <div className="set-desc">{desc}</div>}
      </div>
      <div className="set-ctrl" ref={ctrlRef}>{children}</div>
    </div>
  );
}

// Nova-style collapsible section row (#92): icon + title + chevron, forced open during search.
export function SetGroup({ icon, title, badge, open, onToggle, children }: { icon: string; title: string; badge?: React.ReactNode; open: boolean; onToggle: () => void; children: React.ReactNode }) {
  return (
    <div className={`set-group ${open ? "open" : ""}`}>
      <button type="button" className="set-group-head" onClick={onToggle}>
        <span className="set-group-ico"><Icon name={icon} size={20} /></span>
        <span className="set-group-title">{title}</span>
        {badge && <span className="upd-badge">{badge}</span>}
        <Icon name="chevron" size={18} className="set-group-chev" />
      </button>
      {open && <div className="set-group-body">{children}</div>}
    </div>
  );
}

// Progressive-disclosure "Advanced" drawer (#215): expert settings stay 1 click away.
export function Advanced({ forceOpen, children }: { forceOpen?: boolean; children: React.ReactNode }) {
  const [open, setOpen] = useState(false);
  const shown = forceOpen === true || open;
  return (
    <div className={`adv ${shown ? "open" : ""}`}>
      <button type="button" className="adv-head" aria-expanded={shown} onClick={() => setOpen(!open)}>
        <span className="badge expert">{t("expert")}</span>
        <span className="adv-title">{t("Réglages avancés")}</span>
        <Icon name="chevron" size={16} className="set-group-chev" />
      </button>
      {shown && <div className="adv-body">{children}</div>}
    </div>
  );
}

// Network interfaces status and up/down toggle (#44).
export function NetInterfaces({ say }: { say: Say }) {
  const [ifs, setIfs] = useState<NetInterface[] | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(async () => {
    try { setIfs(await api.netInterfaces()); } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
  }, [say]);
  useEffect(() => { load(); }, [load]);
  const toggle = async (name: string, up: boolean) => {
    setBusy(true);
    try {
      setIfs(await api.netInterfaceAction(name, up ? "down" : "up"));
      say(up ? `${name} désactivée` : `${name} activée`);
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setBusy(false); }
  };
  if (!ifs) return <div className="empty">{t("Chargement…")}</div>;
  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 6, minWidth: 440 }}>
      {ifs.map((i) => (
        <div key={i.name} className="mr-peer" style={{ justifyContent: "space-between" }}>
          <div style={{ minWidth: 0 }}>
            <div className="mr-name">
              {i.name} {i.wifi && <span className="badge">Wi-Fi</span>} {i.loopback && <span className="badge">loopback</span>} {i.default_route && <span className="badge">{t("route par défaut")}</span>}
            </div>
            <div className="mr-base">{i.ips.join(", ") || t("pas d'adresse IP")}{i.mac ? ` · ${i.mac}` : ""}</div>
          </div>
          <div style={{ display: "flex", gap: 6, alignItems: "center", flex: "none" }}>
            <span className={`badge ${i.up ? "live" : ""}`}>{i.up ? t("active") : t("inactive")}</span>
            {!i.loopback && (
              <button className="btn ghost sm" disabled={busy} onClick={() => toggle(i.name, i.up)}>
                {i.up ? t("Désactiver") : t("Activer")}
              </button>
            )}
          </div>
        </div>
      ))}
      <button className="btn ghost sm" style={{ alignSelf: "flex-start" }} onClick={load} disabled={busy}>
        <Icon name="refresh" size={16} /> {t("Actualiser")}
      </button>
    </div>
  );
}

/** Match cpal device name ("Headphones (2- iBasso-DC03-Pro)") against WASAPI name ("Headphones (iBasso-DC03-Pro)"). */
export function sameDevice(a: string, b: string): boolean {
  const norm = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");
  const x = norm(a), y = norm(b);
  return x.length > 0 && y.length > 0 && (x.includes(y) || y.includes(x));
}

export function DopBanner({ carrier, dop, deviceName, backend, say, onChanged }: { carrier: number; dop: DopStatus; deviceName: string | null; backend: string | null; say: Say; onChanged: () => void }) {
  const [busy, setBusy] = useState(false);
  const dev = dop.devices.find((d) => deviceName != null && sameDevice(d.name, deviceName));
  const mix = dev?.mix ?? null;
  // Windows shared-mode mix format only matters on the cpal shared backend.
  if (backend !== "cpal") return null;
  // Warn only when the shared mix sample rate differs from the DoP carrier rate.
  if (!dop.windows || !mix || mix.rate === carrier) return null;
  const run = async (fn: () => Promise<{ ok: boolean; message: string }>) => {
    setBusy(true);
    try { const r = await fn(); say(r.message, r.ok ? undefined : "error"); onChanged(); }
    catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setBusy(false); }
  };
  return (
    <div className="dop-banner">
      <span className="pill warn">DoP</span>
      <span className="dop-text">
        Le DAC n'est pas réglé pour le DoP (mix actuel : <b>{fmtMix(mix)}</b>, porteuse : <b>24 bits / {carrier} Hz</b>) — le .dsf risque de sortir en bruit.
        Appliquez le format au repos, puis rebranchez le DAC ou redémarrez Audio Windows.
      </span>
      <button className="btn sm" disabled={busy} onClick={() => run(() => api.dopSetup(carrier, deviceName))}>
        Appliquer 24 bits / {carrier} Hz
      </button>
      <button className="btn ghost sm" disabled={busy} onClick={() => run(() => api.restartAudio())}>
        Redémarrer Audio Windows
      </button>
    </div>
  );
}

export function StreamCacheRow({
  enabled,
  streamCache,
  busy,
  onToggle,
  onClear,
}: {
  enabled: boolean;
  streamCache: StreamCacheInfo | null;
  busy: boolean;
  onToggle: (v: boolean) => void;
  onClear: () => void;
}) {
  return (
    <SetRow
      label={t("Cache des flux Archive.org")}
      desc={t("Mise en cache progressive des pistes, pré-roll et préchargement. Quota LRU : 2 Go.")}
    >
      <div style={{ display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
        <Switch checked={enabled} label={t("Cache des flux Archive.org")} onChange={onToggle} />
        {streamCache && (
          <span className="badge">
            {fmtBytes(streamCache.bytes)} / {fmtBytes(streamCache.quota_bytes)} · {t("{count} piste(s) en cache", { count: streamCache.files })}
          </span>
        )}
        <button className="btn ghost sm" disabled={busy} onClick={onClear}>
          {busy ? "…" : t("Vider le cache")}
        </button>
      </div>
    </SetRow>
  );
}
