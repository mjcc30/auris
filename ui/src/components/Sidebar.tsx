import { fmtTime, type AlarmsInfo, type LibraryStats, type Source, type SourceHealth, type SystemInfo, type UpnpDevice } from "../api";
import { Icon } from "../Icon";
import { t } from "../i18n";
import { fmtPlaytime } from "../player";
import { dotClassOf, dotTitleOf } from "../sourcehealth";
import { kindIconName } from "../sources";
import { cl } from "../text";
import type { View } from "../views/types";

/** Full counters line for its tooltip and screen readers (#669): the visible one is truncated. */
function statsFull(s: LibraryStats): string {
  return `${cl(s.artists, "artiste", "artistes")} · ${cl(s.albums, "album", "albums")} · ${cl(s.tracks, "titre", "titres")} · ${t("durée totale {time}", { time: fmtPlaytime(s.playtime_secs) })}`;
}

export function Sidebar({ view, setView, open, onClose, sources, health, browseSrc, openSource, system, stats, upnpDevs, upnpScanning, onScanUpnp, onOpenUpnp, alarms, onOpenPower }: {
  view: View; setView: (v: View) => void; open: boolean; onClose: () => void; sources: Source[]; health: Record<string, SourceHealth>;
  browseSrc: string | null; openSource: (id: string) => void; system: SystemInfo | null;
  stats: LibraryStats | null; upnpDevs: UpnpDevice[]; upnpScanning: boolean;
  onScanUpnp: () => void; onOpenUpnp: (location: string) => void;
  alarms: AlarmsInfo | null; onOpenPower: () => void;
}) {
  const nav: [View, string, string][] = [
    ["home", t("Accueil"), "home"],
    ["library", t("Bibliothèque"), "note"],
    ["browse", t("Parcourir"), "folder"],
    ["search", t("Recherche"), "search"],
    ["radios", t("Radios"), "radio"],
    ["queue", t("File d'attente"), "queue"],
    ["downloads", t("Téléchargements"), "download"],
    ["playlists", t("Listes de lecture"), "playlist"],
    ["favorites", t("Favoris"), "heart"],
    ["sources", t("Sources"), "server"],
    ["multiroom", t("Multiroom"), "group"],
    ["plugins", t("Plugins"), "puzzle"],
    ["settings", t("Réglages"), "gear"],
  ];
  return (
    <nav className={`sidebar${open ? " open" : ""}`}>
      <div className="logo"><Icon name="harp" size={28} /> auris<button className="icon-btn nav-toggle" style={{ marginLeft: "auto" }} aria-label={t("Fermer le menu")} onClick={onClose}><Icon name="close" size={18} /></button></div>
      {/* #320 : la nav + les sources scrollent dans leur propre zone, le footer
          .sysinfo (compteurs + build) reste épinglé en bas, toujours visible. */}
      <div className="sidebar-scroll">
      {nav.map(([v, label, icon]) => (
        <div key={v} className={`nav-item ${view === v ? "active" : ""}`} onClick={() => setView(v)}>
          <Icon name={icon} size={22} /><span>{label}</span>
        </div>
      ))}
      <div className="sep" />
      <div className="sources-label">{t("Vos sources")}</div>
      <div className="sources-list">
        {sources.map((s) => (
          <div key={s.id} className={`src-item ${view === "browse" && browseSrc === s.id ? "active" : ""}`} onClick={() => openSource(s.id)}>
            <span className="src-name"><Icon name={kindIconName(s.kind)} size={18} /> {s.name}</span>
            <span className={`dot ${dotClassOf(s.enabled, health[s.id])}`} title={dotTitleOf(s.enabled, health[s.id])} />
          </div>
        ))}
      </div>
      <div className="sep" />
      <div className="sources-label">
        {t("Serveurs UPnP")}
        <button className="icon-btn" title={t("Actualiser la découverte UPnP (SSDP)")} disabled={upnpScanning} onClick={onScanUpnp}>
          <Icon name="refresh" size={14} />
        </button>
      </div>
      <div className="sources-list">
        {upnpDevs.map((d) => (
          <div key={d.location} className={`src-item ${view === "browse" && browseSrc?.startsWith(`upnp://${d.location}`) ? "active" : ""}`}
            title={d.location} onClick={() => onOpenUpnp(d.location)}>
            <span className="src-name"><Icon name="server" size={18} /> {d.friendly_name}</span>
          </div>
        ))}
        {!upnpScanning && upnpDevs.length === 0 && (
          <div className="src-empty">{t("Aucun serveur UPnP détecté — bouton actualiser, ou ajoutez une URL UPnP dans Sources.")}</div>
        )}
        {upnpScanning && <div className="src-empty">{t("Découverte UPnP en cours…")}</div>}
      </div>
      </div>
      {/* #436 : rangée d'icônes système en bas du rail, façon Nova */}
      <div className="sys-icons">
        <button className={`icon-btn sys-ic ${view === "multiroom" ? "active" : ""}`}
          aria-label={t("Multiroom")} title={t("Multiroom")}
          onClick={() => { setView("multiroom"); onClose(); }}>
          <Icon name="group" size={20} />
        </button>
        <button className={`icon-btn sys-ic ${alarms?.sleep_remaining_secs != null ? "active" : ""}`}
          aria-label={t("Minuterie de veille")}
          title={alarms?.sleep_remaining_secs != null
            ? t("Minuterie de sommeil : pause automatique dans {duree}", { duree: fmtTime(alarms.sleep_remaining_secs) })
            : t("Minuterie de sommeil (Réglages → Lecture)")}
          onClick={() => { setView("settings"); onClose(); }}>
          <Icon name="moon" size={20} />
        </button>
        <button className={`icon-btn sys-ic ${alarms?.wake_time ? "active" : ""}`}
          aria-label={t("Réveil")}
          title={alarms?.wake_time
            ? t("Réveil programmé à {heure} (heure locale)", { heure: alarms.wake_time })
            : t("Réveil (Réglages → Lecture)")}
          onClick={() => { setView("settings"); onClose(); }}>
          <Icon name="alarm" size={20} />
        </button>
        <button className="icon-btn sys-ic"
          aria-label={t("Alimentation")} title={t("Alimentation — redémarrer ou éteindre Auris")}
          onClick={() => { onOpenPower(); onClose(); }}>
          <Icon name="power" size={20} />
        </button>
      </div>
      {system && (
        <div
          className="sysinfo"
          title={`${system.name} v${system.version} — build ${system.git} · compilé le ${system.build_time} · ${system.os}/${system.arch}`}
        >
          <span className="ver">v{system.version}</span>
          <span className="git">{system.git}</span>
          {stats && stats.tracks > 0 && (
            <span className="stats" tabIndex={0}
              title={statsFull(stats)} aria-label={statsFull(stats)}>{cl(stats.artists, "artiste", "artistes")} · {cl(stats.albums, "album", "albums")} · {cl(stats.tracks, "titre", "titres")} · {fmtPlaytime(stats.playtime_secs)}</span>
          )}
        </div>
      )}
    </nav>
  );
}
