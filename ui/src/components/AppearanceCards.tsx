// #435 — Apparence en cartes à aperçu façon Nova : mode Clair/Sombre/Système,
// packs de thème (aperçu coloré depuis le CSS du pack), arrière-plan
// (Aucun / Pochette glow / image personnalisée).

import { useEffect, useState } from "react";

import type { PackEntry } from "../api";
import { BG_COVER, MODE_PALETTES, parsePackPalette, type Palette } from "../appearance";
import { t } from "../i18n";

const MODE_IDS = ["light", "dark", "system"] as const;
const MODE_LABELS: Record<string, string> = { light: "Clair", dark: "Sombre", system: "Système" };

function Preview({ pal, split }: { pal: Palette; split?: boolean }) {
  return (
    <span className="app-preview" aria-hidden="true">
      <span className="pv-rail" style={{ background: pal.surface }} />
      <span className="pv-main" style={split
        ? { background: `linear-gradient(90deg, ${MODE_PALETTES.dark.bg} 50%, ${MODE_PALETTES.light.bg} 50%)` }
        : { background: pal.bg }}>
        <span className="pv-block" style={{ background: pal.accent }} />
        <span className="pv-block sm" style={{ background: pal.surface, border: `1px solid ${pal.bg}` }} />
        <span className="pv-bar" style={{ background: pal.accent, opacity: 0.7 }} />
      </span>
    </span>
  );
}

function Card({ active, label, onClick, children }: { active: boolean; label: string; onClick: () => void; children: React.ReactNode }) {
  return (
    <button type="button" className={`app-card ${active ? "active" : ""}`} aria-pressed={active} onClick={onClick}>
      {children}
      <span className="app-name">{label}</span>
    </button>
  );
}

/** Cartes de sélection du thème : 3 modes intégrés + packs CSS disponibles. */
export function ThemeCards({ value, packs, onChange }: { value: string; packs: PackEntry[]; onChange: (v: string) => void }) {
  const [pals, setPals] = useState<Record<string, Palette>>({});
  const packThemes = packs.filter((p) => !MODE_IDS.includes(p.id as (typeof MODE_IDS)[number]));

  useEffect(() => {
    let cancelled = false;
    const fallback = MODE_PALETTES.dark;
    for (const p of packThemes) {
      if (pals[p.id]) continue;
      fetch(`/api/packs/theme/${encodeURIComponent(p.id)}.css`)
        .then((r) => (r.ok ? r.text() : Promise.reject(new Error(String(r.status)))))
        .then((css) => { if (!cancelled) setPals((prev) => ({ ...prev, [p.id]: parsePackPalette(css, prev[p.id] ?? fallback) })); })
        .catch(() => { if (!cancelled) setPals((prev) => ({ ...prev, [p.id]: prev[p.id] ?? fallback })); });
    }
    return () => { cancelled = true; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [packs]);

  return (
    <div className="app-cards">
      {MODE_IDS.map((id) => (
        <Card key={id} active={value === id} label={t(MODE_LABELS[id])} onClick={() => onChange(id)}>
          <Preview pal={MODE_PALETTES[id] ?? MODE_PALETTES.dark} split={id === "system"} />
        </Card>
      ))}
      {packThemes.map((p) => (
        <Card key={p.id} active={value === p.id} label={t(p.name)} onClick={() => onChange(p.id)}>
          <Preview pal={pals[p.id] ?? MODE_PALETTES.dark} />
        </Card>
      ))}
    </div>
  );
}

/** Cartes d'arrière-plan : Aucun / Pochette (glow) / image personnalisée. */
export function BackgroundCards({ value, onChange }: { value: string | null; onChange: (v: string | null) => void }) {
  const [customOpen, setCustomOpen] = useState(false);
  const custom = value !== null && value !== BG_COVER;
  return (
    <div className="set-cards-wrap" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
      <div className="app-cards">
        <Card active={value === null && !customOpen} label={t("Aucun")} onClick={() => { setCustomOpen(false); onChange(null); }}>
          <Preview pal={MODE_PALETTES.dark} />
        </Card>
        <Card active={value === BG_COVER && !customOpen} label={t("Pochette (glow)")} onClick={() => { setCustomOpen(false); onChange(BG_COVER); }}>
          <span className="app-preview" aria-hidden="true">
            <span className="pv-rail" style={{ background: MODE_PALETTES.dark.surface }} />
            <span className="pv-main" style={{ background: "radial-gradient(circle at 70% 30%, #d4af37 0%, #121212 70%)" }}>
              <span className="pv-block" style={{ background: "#d4af37" }} />
              <span className="pv-block sm" style={{ background: MODE_PALETTES.dark.surface }} />
              <span className="pv-bar" style={{ background: "#d4af37", opacity: 0.7 }} />
            </span>
          </span>
        </Card>
        <Card active={custom || customOpen} label={t("Image personnalisée")} onClick={() => setCustomOpen(true)}>
          <Preview pal={MODE_PALETTES.dark} />
        </Card>
      </div>
      {(custom || customOpen) && (
        <input type="text" value={custom ? value : ""} placeholder="https://…/fond.jpg" aria-label={t("Image personnalisée")}
          onChange={(e) => onChange(e.target.value.trim() || null)} />
      )}
    </div>
  );
}
