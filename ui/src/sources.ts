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

/// Sous-dossier des enregistrements radio dans une source locale (miroir de
/// `RECORD_SUBDIR` dans crates/auris-web/src/recorder.rs).
export const RECORD_SUBDIR = "Enregistrements radio";

/// Chemin relatif décodé d'un URI `src://<id>/<rel>` (percent-decoding, comme
/// `parse_src_uri` côté Rust), ou null si l'URI n'est pas une source fichier.
export function relPathFromUri(uri: string): string | null {
  if (!uri.startsWith("src://")) return null;
  const rest = uri.slice("src://".length);
  const slash = rest.indexOf("/");
  if (slash < 0) return "";
  try {
    return decodeURIComponent(rest.slice(slash + 1));
  } catch {
    return rest.slice(slash + 1);
  }
}

/// Vrai si l'URI désigne un fichier strictement sous `<source>/Enregistrements radio/`
/// (suppression #184 scopée à ce dossier côté backend).
export function isRecordingUri(uri: string): boolean {
  const rel = relPathFromUri(uri);
  return rel !== null && rel.startsWith(`${RECORD_SUBDIR}/`) && rel.length > RECORD_SUBDIR.length + 1 && !rel.endsWith("/");
}
/// Identifiant archive.org d'un URI `src://<id>/item/<identifier>` (#150), ou null.
export function archiveItemId(uri: string): string | null {
  const m = /^src:\/\/[^/]+\/item\/([^/]+)\/?$/.exec(uri);
  return m ? decodeURIComponent(m[1]) : null;
}
