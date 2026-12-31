import { useEffect, useState } from "react";
import { Icon } from "../../Icon";
import type { Settings } from "../../api";
import { copyText } from "../../clipboard";
import { Switch } from "../../components/Switch";
import { t } from "../../i18n";
import {
  appHost,
  dlnaUrl,
  fetchMusicApps,
  hasToken,
  mpdErrorText,
  subsonicUrl,
  type MusicApps,
  type PageAddress,
} from "../../musicApps";
import { SetRow, type UpdateSettingsFn } from "./primitives";
import "../../music-apps.css";
import type { Say } from "../../components/Toast";

type ServerSwitch = "subsonic_server" | "mpd_server" | "dlna_renderer";

/** One value to type in an app, with its Copy button. */
function Value({ label, value, server, onCopy }: { label: string; value: string; server: string; onCopy: (v: string) => void }) {
  return (
    <span className="ma-value">
      <span className="ma-value-label">{label}</span>
      <span className="ma-copy">
        <code>{value}</code>
        <button type="button" className="icon-btn" title={t("Copier")} aria-label={`${t("Copier")} : ${server}, ${label}`} onClick={() => onCopy(value)}>
          <Icon name="copy" size={16} />
        </button>
      </span>
    </span>
  );
}

/** Presentation only: how to sign in, then one row per server. */
export function MusicAppsPanel({ apps, page, token, deviceName, switches, onSwitch, onCopy, onOpenToken }: {
  /** null while loading: the addresses then fall back to the browser's. */
  apps: MusicApps | null;
  page: PageAddress;
  token: string | null;
  deviceName: string;
  switches: Record<ServerSwitch, boolean>;
  onSwitch: (server: ServerSwitch, on: boolean) => void;
  onCopy: (value: string) => void;
  onOpenToken: () => void;
}) {
  const subsonic = t("API Subsonic");
  const mpd = t("Serveur MPD");
  const dlna = t("Enceinte DLNA");
  const mpdError = apps && switches.mpd_server ? mpdErrorText(apps.mpd.error, apps.mpd.port) : null;
  return (
    <div className="music-apps">
      {hasToken(token) ? (
        <SetRow label={t("Se connecter depuis une application")} desc={t("Un jeton d'accès est défini. Dans l'application, tapez n'importe quel nom d'utilisateur et le jeton d'accès comme mot de passe (MPD ne demande que le mot de passe).")}>
          <button type="button" className="btn ghost sm" onClick={onOpenToken}>{t("Voir le réglage du jeton")}</button>
        </SetRow>
      ) : (
        <div className="ma-warn" role="note">
          <strong>{t("Aucun jeton d'accès : tout appareil du réseau peut utiliser ces serveurs.")}</strong>
          <p>{t("Pour l'instant, une application accepte n'importe quel nom d'utilisateur et mot de passe. Avec un jeton, c'est lui qu'il faudra taper comme mot de passe.")}</p>
          <button type="button" className="btn sm" onClick={onOpenToken}>{t("Définir un jeton d'accès")}</button>
        </div>
      )}
      <SetRow label={subsonic} desc={
        <>
          {t("Pour Symfonium, Tempus, Chora, Outro…")}
          <Value label={t("Adresse")} value={subsonicUrl(page, apps?.lan_address)} server={subsonic} onCopy={onCopy} />
        </>
      }>
        <Switch checked={switches.subsonic_server} label={subsonic} onChange={(v) => onSwitch("subsonic_server", v)} />
      </SetRow>
      <SetRow label={mpd} desc={
        <>
          {t("Pour M.A.L.P. et les autres apps MPD")}
          <Value label={t("Adresse")} value={appHost(page.hostname, apps?.lan_address)} server={mpd} onCopy={onCopy} />
          {apps && <Value label={t("Port")} value={String(apps.mpd.port)} server={mpd} onCopy={onCopy} />}
          {mpdError && <span className="ma-error" role="alert">{mpdError}</span>}
        </>
      }>
        <Switch checked={switches.mpd_server} label={mpd} onChange={(v) => onSwitch("mpd_server", v)} />
      </SetRow>
      <SetRow label={dlna} desc={
        <>
          {t("Dans BubbleUPnP, Hi-Fi Cast…, choisissez « {name} » pour y envoyer de la musique. DLNA n'a pas de mot de passe : le jeton d'accès ne protège pas cette enceinte.", { name: deviceName })}
          {apps && <Value label={t("Adresse")} value={dlnaUrl(apps.lan_address, apps.web_port)} server={dlna} onCopy={onCopy} />}
        </>
      }>
        <Switch checked={switches.dlna_renderer} label={dlna} onChange={(v) => onSwitch("dlna_renderer", v)} />
      </SetRow>
    </div>
  );
}

/** Loads `GET /api/music-apps` when the section opens (it only mounts then). */
export function MusicAppsCard({ settings, updateSettings, say, onOpenToken }: {
  settings: Settings;
  updateSettings: UpdateSettingsFn;
  say: Say;
  onOpenToken: () => void;
}) {
  const [apps, setApps] = useState<MusicApps | null>(null);
  const nw = settings.network;
  // the server opens the port before it answers the change: read its state after
  useEffect(() => {
    fetchMusicApps().then(setApps).catch((e) => say(e instanceof Error ? e.message : String(e), "error"));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nw.mpd_server]);

  return (
    <MusicAppsPanel apps={apps} page={window.location} token={settings.system.access_token}
      deviceName={settings.system.device_name}
      switches={nw}
      onSwitch={(server, on) => { void updateSettings((s) => ({ ...s, network: { ...s.network, [server]: on } })); }}
      onCopy={async (v) => { const ok = await copyText(v); say(ok ? t("Copié dans le presse-papiers") : t("Copie impossible"), ok ? undefined : "error"); }}
      onOpenToken={onOpenToken} />
  );
}
