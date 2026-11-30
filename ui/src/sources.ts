// Kinds de sources : onglets, icônes et libellés (pur, testé unitairement).

import type { BrowseEntry, Source, UpnpDevice } from "./api";

export type SourceKindTab = "local" | "usb" | "smb" | "radio" | "http" | "upnp" | "qobuz" | "tidal" | "linein" | "archive" | "deezer" | "jamendo" | "youtube";
export function kindIconName(kind: string): string {
  switch (kind) {
    case "usb": return "usb";
    case "smb": return "server";
    case "upnp": return "server";
    case "radio": return "radio";
    case "http": return "link";
    case "qobuz": return "note";
    case "tidal": return "note";
    case "linein": return "link";
    case "archive": return "globe";
    case "deezer": return "note";
    case "jamendo": return "globe";
    case "youtube": return "play";
    default: return "folder";
  }
}

export function kindLabel(kind: string): string {
  switch (kind) {
    case "usb": return "USB";
    case "smb": return "SMB · CIFS";
    case "upnp": return "UPnP/DLNA";
    case "radio": return "Radio";
    case "http": return "HTTP";
    case "qobuz": return "Qobuz";
    case "tidal": return "Tidal";
    case "linein": return "Line-in / optique / HDMI";
    case "archive": return "Internet Archive";
    case "deezer": return "Deezer (extraits 30 s)";
    case "jamendo": return "Jamendo (Creative Commons)";
    case "youtube": return "YouTube (yt-dlp)";
    default: return "Dossier local";
  }
}

/// Racine « Toutes les sources » de Parcourir (#160) : chaque source active devient
/// un dossier `src://<id>/`, chaque serveur UPnP découvert un dossier `upnp://<location>`.
export function allSourcesEntries(sources: Source[], upnpDevs: UpnpDevice[]): BrowseEntry[] {
  const out: BrowseEntry[] = [];
  for (const s of sources) {
    if (!s.enabled) continue;
    out.push({ name: s.name, uri: `src://${s.id}/`, is_dir: true, size: null, format: null, is_audio: false });
  }
  for (const d of upnpDevs) {
    out.push({ name: d.friendly_name, uri: `upnp://${d.location}`, is_dir: true, size: null, format: null, is_audio: false });
  }
  return out;
}

/// Inverse de l'URI racine d'une source : `src://nas/` -> « nas », `upnp://h:8200` -> « upnp://h:8200 ».
export function sourceIdFromUri(uri: string): string | null {
  if (uri.startsWith("src://")) return uri.slice("src://".length).replace(/\/+$/, "");
  if (uri.startsWith("upnp://")) return uri;
  return null;
}
