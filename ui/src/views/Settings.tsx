import { useCallback, useEffect, useState } from "react";
import { Icon } from "../Icon";
import { api, type DopStatus, type Packs, type Settings, type SystemInfo } from "../api";
import { t } from "../i18n";
import { useAppearancePacksSections } from "./settings/AppearancePacksSections";
import { BluetoothCard } from "./settings/BluetoothCard";
import { CamillaCard, DopWindowsCard, RipCdCard } from "./settings/DeviceCards";
import { ActiveSharesCard, useIntegrationsNetworkSections } from "./settings/IntegrationsNetworkSections";
import { MusicAppsCard } from "./settings/MusicAppsCard";
import { usePlaybackEqualizerSections } from "./settings/PlaybackEqualizerSections";
import { RemoteAccessCard } from "./settings/RemoteAccessCard";
import { useSystemSection } from "./settings/SystemSection";
import { DopBanner, SetGroup, StreamCacheRow, type SettingsSection } from "./settings/primitives";
import type { Say } from "../components/Toast";

export { BluetoothCard, DopBanner, StreamCacheRow };

export function SettingsView({ settings, updateSettings, say, refresh, packs, system }: {
  settings: Settings | null;
  updateSettings: (patch: (s: Settings) => Settings, ok?: string) => Promise<void>;
  say: Say;
  refresh: () => Promise<void>;
  packs: Packs | null;
  system: SystemInfo | null;
}) {
  // Local search query independent from the topbar query (#500, #473).
  const [q, setQ] = useState("");
  // Expanded Nova-style section (#461: System first and expanded by default).
  const [openSec, setOpenSec] = useState<string | null>(t("Système"));

  // Windows DoP / WASAPI status.
  const [dop, setDop] = useState<DopStatus | null>(null);
  const loadDop = useCallback(() => { api.dopStatus().then(setDop).catch(() => { }); }, []);
  useEffect(() => { loadDop(); }, [loadDop]);

  const qn = q.trim().toLowerCase();
  const show = (label: string, desc?: string) =>
    !qn || label.toLowerCase().includes(qn) || (desc ?? "").toLowerCase().includes(qn);

  const sys = useSystemSection({ settings, system, updateSettings, refresh, say, show });
  const playbackEq = usePlaybackEqualizerSections({ settings, updateSettings, say, show, forceOpen: qn !== "" });
  const appearancePacks = useAppearancePacksSections({ settings, packs, updateSettings, refresh, say, show });
  const integrations = useIntegrationsNetworkSections({ settings, updateSettings, say, show });

  // #850: "Configurer le jeton d'accès" opens System and scrolls to the token row.
  const openToken = () => {
    setQ("");
    setOpenSec(t("Système"));
    setTimeout(() => document.getElementById("set-access-token")?.scrollIntoView({ block: "center" }), 50);
  };

  if (!settings || !sys.section) return <div className="empty">{t("Chargement des réglages…")}</div>;

  const sections: SettingsSection[] = [
    sys.section,
    ...playbackEq,
    ...appearancePacks,
    ...integrations.sections,
    {
      icon: "cast",
      title: t("Applications musicales"),
      rows: [
        show(t("Applications musicales"), "Subsonic Symfonium Tempus Chora Outro DSub MPD MPDroid M.A.L.P. DLNA UPnP BubbleUPnP port jeton token") && (
          <MusicAppsCard key="music-apps" settings={settings} updateSettings={updateSettings} say={say} onOpenToken={openToken} />
        ),
      ],
    },
    {
      icon: "globe",
      title: t("Accès distant"),
      rows: [
        show("Accès distant", "Tailscale, HTTPS, jeton d'accès, proxy TLS, tailnet") && (
          <RemoteAccessCard key="remote" settings={settings} updateSettings={updateSettings} say={say} onOpenToken={openToken} />
        ),
      ],
    },
  ].map((sec) => ({ ...sec, rows: sec.rows.filter(Boolean) }));

  const visible = sections.filter((s) => s.rows.length > 0);

  return (
    <div className="settings">
      <div className="input-wrap settings-search">
        <Icon name="search" size={16} />
        <input type="text" aria-label={t("Rechercher dans les réglages…")} placeholder={t("Rechercher dans les réglages…")} value={q} onChange={(e) => setQ(e.target.value)} />
      </div>
      {visible.length === 0 && <div className="empty">{t("Aucun réglage ne correspond à « {q} ».", { q })}</div>}
      {visible.map((sec) => (
        <SetGroup key={sec.title} icon={sec.icon} title={sec.title} badge={sec.badge}
          open={qn ? true : openSec === sec.title}
          onToggle={() => setOpenSec(openSec === sec.title ? null : sec.title)}>
          {sec.rows}
        </SetGroup>
      ))}
      {show("DoP", "Régler le DAC pour la lecture DSD (fichiers .dsf) en DoP") && dop?.windows && (
        <SetGroup icon="chip" title="DoP — DAC USB (Windows)" open={qn !== "" || openSec === "dop"} onToggle={() => setOpenSec(openSec === "dop" ? null : "dop")}>
          <DopWindowsCard dop={dop} loadDop={loadDop} forceOpen={qn !== ""} say={say} />
        </SetGroup>
      )}
      {show("Liens de partage") && (
        <SetGroup icon="link" title={t("Liens de partage actifs")} open={qn !== "" || openSec === "shares"} onToggle={() => setOpenSec(openSec === "shares" ? null : "shares")}>
          <ActiveSharesCard shares={integrations.shares} loadShares={integrations.loadShares} say={say} />
        </SetGroup>
      )}
      {sys.modals}
      {show("Rip CD", "Ripper un CD audio avec whipper (AccurateRip)") && (
        <SetGroup icon="disc" title={`${t("Rip CD")} — whipper`} open={qn !== "" || openSec === "rip"} onToggle={() => setOpenSec(openSec === "rip" ? null : "rip")}>
          <RipCdCard say={say} />
        </SetGroup>
      )}
      {show("Spotify Connect", "Écouter Spotify sur Auris depuis l'app Spotify (librespot)") && (
        <SetGroup icon="spotify" title={`${t("Spotify Connect")} — librespot`} open={qn !== "" || openSec === "spotify"} onToggle={() => setOpenSec(openSec === "spotify" ? null : "spotify")}>
          <section className="set-card">
            <p className="muted">{t("Spotify Connect se configure désormais dans Sources, comme Qobuz, Tidal ou YouTube (#737).")}</p>
            <p><a href="#/sources" className="btn">{t("Ouvrir Sources")}</a></p>
          </section>
        </SetGroup>
      )}
      {show("Bluetooth", "Sortir le son vers un casque / une enceinte Bluetooth (A2DP)") && (
        <SetGroup icon="bluetooth" title={`${t("Bluetooth")} — ${t("Sortie audio")}`} open={qn !== "" || openSec === "bluetooth"} onToggle={() => setOpenSec(openSec === "bluetooth" ? null : "bluetooth")}>
          <BluetoothCard settings={settings} updateSettings={updateSettings} say={say} />
        </SetGroup>
      )}
      {show("CamillaDSP", "Déléguer le traitement audio (convolution, correction de pièce) à une instance CamillaDSP") && (
        <SetGroup icon="wave" title="CamillaDSP — convolution / correction de pièce" open={qn !== "" || openSec === "camilla"} onToggle={() => setOpenSec(openSec === "camilla" ? null : "camilla")}>
          <CamillaCard settings={settings} updateSettings={updateSettings} say={say} />
        </SetGroup>
      )}
    </div>
  );
}
