// Kinds de sources : onglets, icônes et libellés (pur, testé unitairement).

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
