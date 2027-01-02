// Kinds de sources : onglets, icônes et libellés (pur, testé unitairement).

import { t } from "./i18n";
import type { BrowseEntry, ResolvedSource, Source, UpnpDevice } from "./api";

export type SourceKindTab = "local" | "usb" | "smb" | "radio" | "http" | "upnp" | "qobuz" | "tidal" | "linein" | "archive" | "deezer" | "spotifyprobe" | "jamendo" | "youtube" | "spotify";
export function kindIconName(kind: string): string {
  switch (kind) {
    case "usb": return "usb";
    case "smb": return "server";
    case "upnp": return "server";
    case "radio": return "radio";
    case "http": return "link";
    case "qobuz": return "qobuz";
    case "tidal": return "tidal";
    case "linein": return "link";
    case "archive": return "archive";
    case "deezer": return "deezer";
    case "spotifyprobe": return "spotify";
    case "jamendo": return "globe";
    case "youtube": return "play";
    case "spotify": return "spotify";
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
    case "spotifyprobe": return "Spotify (extraits 30 s)";
    case "jamendo": return "Jamendo (Creative Commons)";
    case "youtube": return "YouTube (yt-dlp)";
    case "spotify": return "Spotify Connect";
    default: return "Dossier local";
  }
}

/// #459 : courte description d'un kind de source, affichée en sous-titre de carte
/// quand le nom de la source répète déjà le libellé du type (sources seedées
/// « Internet Archive », « Deezer · extraits 30 s »…).
export function kindBlurb(kind: string): string {
  switch (kind) {
    case "local": return "Fichiers de cet appareil";
    case "usb": return "Disque ou clé USB";
    case "smb": return "Partage réseau (NAS)";
    case "upnp": return "Serveur DLNA du réseau";
    case "radio": return "Flux web radio";
    case "http": return "Playlist ou fichier HTTP";
    case "qobuz": return "Streaming avec votre compte Qobuz";
    case "tidal": return "Streaming avec votre compte Tidal";
    case "linein": return "Entrée audio en direct";
    case "archive": return "Catalogue gratuit d'archive.org";
    case "deezer": return "Extraits 30 s — API publique Deezer";
    case "spotifyprobe": return "Extraits 30 s — pages publiques Spotify, sans compte";
    case "jamendo": return "Musique Creative Commons";
    case "youtube": return "Lecture audio via yt-dlp";
    case "spotify": return "Auris apparaît comme enceinte dans l'app Spotify";
    default: return kindLabel(kind);
  }
}

/// #459 : sous-titre de la carte source (Accueil « Vos sources », quick actions,
/// racine « Toutes les sources » de Parcourir) : le label du type, sauf si le nom
/// le répète déjà — auquel cas on affiche la description du type à la place.
export function sourceCardSub(s: { name: string; kind: string }): string {
  const label = kindLabel(s.kind);
  const norm = (v: string) => v.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/[^a-z0-9]+/g, " ").trim();
  return norm(s.name) === norm(label) ? kindBlurb(s.kind) : label;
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

/// #430 : kinds « cloud / streaming » — la racine « Toutes les sources » est
/// découpée en sections façon Nova : « Ma musique » (local, USB, SMB, UPnP,
/// line-in…) vs « Streaming & radios » (webradio, HTTP, Qobuz, Tidal…).
export const STREAMING_KINDS: ReadonlySet<string> = new Set([
  "radio", "http", "qobuz", "tidal", "deezer", "spotifyprobe", "jamendo", "youtube", "archive", "spotify",
]);

/// #463 : kinds « fichiers » qu'on peut (re)scanner/réindexer — local, USB,
/// SMB, UPnP. `linein` est une entrée live et les kinds streaming n'ont aucun
/// fichier local à indexer : pas de scan pour eux.
export const SCANNABLE_KINDS: ReadonlySet<string> = new Set(["local", "usb", "smb", "upnp"]);

export function isScannableKind(kind: string): boolean {
  return SCANNABLE_KINDS.has(kind);
}

/// Regroupe les entrées de la racine « Toutes les sources » en deux sections.
/// Les serveurs UPnP et les kinds inconnus retombent côté « Ma musique ».
export function groupRootEntries(entries: BrowseEntry[], sources: Source[], upnpDevs: UpnpDevice[]): { music: BrowseEntry[]; streaming: BrowseEntry[] } {
  const srcById = new Map(sources.map((s) => [s.id, s]));
  const upnpLocs = new Set(upnpDevs.map((d) => d.location));
  const music: BrowseEntry[] = [];
  const streaming: BrowseEntry[] = [];
  for (const e of entries) {
    const sid = sourceIdFromUri(e.uri);
    if (sid && sid.startsWith("upnp://")) { music.push(e); continue; }
    if (sid && upnpLocs.has(sid.slice("upnp://".length))) { music.push(e); continue; }
    const kind = sid ? srcById.get(sid)?.kind : undefined;
    if (kind && STREAMING_KINDS.has(kind)) streaming.push(e);
    else music.push(e);
  }
  return { music, streaming };
}

/// Extracts the source id from any `src://<id>/...` URI, or returns `upnp://...` as-is (#767).
export function sourceIdFromUri(uri: string): string | null {
  if (uri.startsWith("src://")) {
    const m = /^src:\/\/([^/?]+)/.exec(uri);
    return m ? m[1] : null;
  }
  if (uri.startsWith("upnp://")) return uri;
  return null;
}

export interface SourceBadge {
  id: string;
  name: string;
  icon: string;
}

/// Resolves a source id to its display label and icon (#767).
export function sourceBadge(sourceId: string | null | undefined, sources: readonly Source[]): SourceBadge | null {
  if (!sourceId) return null;
  const found = sources.find((s) => s.id === sourceId);
  if (found) return { id: found.id, name: found.name, icon: kindIconName(found.kind) };
  if (sourceId === "local") return { id: "local", name: kindLabel("local"), icon: kindIconName("local") };
  return { id: sourceId, name: sourceId, icon: "folder" };
}

/// Libellé de la copie réellement jouée d'un titre Spotify (#833) ou Deezer
/// (#1217) : « Spotify → Internet Archive (copie trouvée | choisie) ».
export function resolvedCopyLabel(r: Pick<ResolvedSource, "source_name" | "origin">, service = "Spotify"): string {
  const origin = r.origin === "chosen" ? t("copie choisie") : t("copie trouvée");
  return t("{service} → {source} ({origin})", { service, source: r.source_name, origin });
}

/// #1217: a Deezer title without a copy plays its 30 s preview. Told by what
/// is played being that short while the title is longer; 0 is not known yet.
export function isDeezerExcerpt(kind: string | undefined, copyKnown: boolean, playedSecs: number | undefined, titleSecs: number | null): boolean {
  return kind === "deezer" && !copyKnown && !!playedSecs && playedSecs <= 31 && (titleSecs ?? 0) > 35;
}

/// Page web publique de la copie jouée d'un titre Spotify (#870) : l'URI
/// `src://…` de la copie traduite en page de sa source (YouTube watch,
/// item archive.org, titre Qobuz/Tidal — formats vérifiés sur le site le
/// 2026-12-20). null quand le kind est inconnu, sans page publique, ou que
/// l'URI n'est pas une `src://<source>/…`.
export function copyPageUrl(uri: string, kind: string | null | undefined): string | null {
  const rel = relPathFromUri(uri);
  if (rel === null || !kind) return null;
  const seg = (re: RegExp): string | null => {
    const m = re.exec(rel);
    return m ? encodeURIComponent(m[1]) : null;
  };
  switch (kind) {
    case "youtube": {
      const id = seg(/^video\/([^/?]+)/);
      return id ? `https://www.youtube.com/watch?v=${id}` : null;
    }
    case "archive": {
      const id = seg(/^(?:item|file)\/([^/?]+)/);
      return id ? `https://archive.org/details/${id}` : null;
    }
    case "qobuz": {
      const id = seg(/^track\/([^/?]+)/);
      return id ? `https://open.qobuz.com/track/${id}` : null;
    }
    case "tidal": {
      const id = seg(/^track\/([^/?]+)/);
      return id ? `https://tidal.com/track/${id}` : null;
    }
    default:
      return null;
  }
}

/// Icône de marque de la source d'une copie (#870) : YouTube a son logo,
/// les autres kinds reprennent leur icône de source.
export function copyIconName(kind: string | null | undefined): string {
  if (!kind) return "link";
  return kind === "youtube" ? "youtube" : kindIconName(kind);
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
/// Vrai si l'URI désigne un dossier item archive.org `src://<id>/item/<identifier>`
/// (query `?format=…` comprise, #552).
export function isArchiveItemUri(uri: string): boolean {
  return /^src:\/\/[^/]+\/item\/[^/?]+(\?[^/]*)?\/?$/.test(uri);
}
/// Identifiant archive.org d'un URI `src://<id>/item/<identifier>` (#150), ou null.
/// La query `?format=…` est ignorée (#552).
export function archiveItemId(uri: string): string | null {
  const m = /^src:\/\/[^/]+\/item\/([^/?]+)(\?[^/]*)?\/?$/.exec(uri);
  return m ? decodeURIComponent(m[1]) : null;
}

/// Dossier commun des pistes d'un album (`src://<source>/<path>/…`) — cible du
/// bouton « Parcourir » (#559). Les albums multi-disques ont un dossier par disque :
/// on remonte au parent commun ; si les pistes couvrent plusieurs sources, on
/// retombe sur le dossier de la première piste.
export function albumFolderUri(uris: string[]): string | null {
  const dirs = uris
    .filter((u) => u.startsWith("src://"))
    .map((u) => u.slice(0, u.lastIndexOf("/")));
  if (!dirs.length) return null;
  let common = dirs[0].split("/");
  for (const d of dirs.slice(1)) {
    const seg = d.split("/");
    let i = 0;
    while (i < common.length && i < seg.length && common[i] === seg[i]) i++;
    common = common.slice(0, i);
  }
  // "src://<source>" au minimum : ["src:", "", "<source>"]
  if (common.length < 3) return dirs[0];
  return common.join("/");
}

/// #510 : kinds dont le backend fournit une URL de pochette distante
/// (`cover_url`, #246) — les lignes audio/articles peuvent alors afficher
/// une vraie image au lieu de l'icône note (les sources fichiers locaux
/// n'en ont pas : la pochette embarquée par piste serait trop coûteuse).
/// #872 : la sonde Spotify sert la pochette de l'entité parsée des pages embed.
export const REMOTE_COVER_KINDS: ReadonlySet<string> = new Set(["qobuz", "jamendo", "archive", "spotifyprobe", "deezer", "tidal", "youtube"]);

export function hasRemoteCovers(kind: string): boolean {
  return REMOTE_COVER_KINDS.has(kind);
}

// #1138: `cover_url` answers for a track only. Asked for a folder, the server
// would list it and open one of its tracks to look for a picture.
const TRACK_COVER_KINDS: ReadonlySet<string> = new Set(["deezer", "tidal", "youtube"]);

export function hasFolderCovers(kind: string): boolean {
  return !TRACK_COVER_KINDS.has(kind);
}

/// #510 : kinds où un dossier 100 % audio s'ouvre automatiquement en vue
/// liste (comme la page playlist de play.qobuz.com) — streaming avec
/// pochettes distantes, hors `archive` (la grille y est attendue, ex. #186).
export const AUTO_LIST_KINDS: ReadonlySet<string> = new Set(["qobuz", "jamendo"]);

export function autoListView(kind: string): boolean {
  return AUTO_LIST_KINDS.has(kind);
}

/// #83 : sections éditoriales Qobuz affichées en rails sur l'accueil
/// (carrousels façon play.qobuz.com quand la source est connectée).
export const QOBUZ_HOME_SECTIONS: ReadonlyArray<{ rel: string; label: string }> = [
  { rel: "discover/new-releases", label: "Albums du moment" },
  { rel: "discover/editor-picks", label: "Sélections de la rédaction" },
  { rel: "magazine/stories/editor-picks", label: "Magazine — À la une" },
];

export interface EditorialRail {
  source: Source;
  rel: string;
  label: string;
  /** Uri browse de la section (`src://<id>/<rel>/`). */
  uri: string;
}

/// #83 : une rail par section éditoriale et par source Qobuz active.
export function editorialRails(sources: Source[]): EditorialRail[] {
  return sources
    .filter((s) => s.kind === "qobuz" && s.enabled)
    .flatMap((s) => QOBUZ_HOME_SECTIONS.map((sec) => ({
      source: s,
      rel: sec.rel,
      label: sec.label,
      uri: `src://${s.id}/${sec.rel}/`,
    })));
}

/** #739 — when editing, the source fields the form does not show (masked
 *  secrets, advanced settings) are sent back as they are; the server keeps a
 *  secret it receives masked. Nothing is kept for a new source or a new kind. */
export function keepEditedFields(editing: Source | null, kind: string): Record<string, unknown> {
  if (!editing || editing.kind !== kind) return {};
  return Object.fromEntries(Object.entries(editing).filter(([k]) => !["id", "name", "enabled", "kind"].includes(k)));
}

/** #875 — the YouTube tab is only offered when yt-dlp is installed (or when
 *  editing an existing YouTube source, whose tab must stay reachable). */
export function showYoutubeTab(ytdlpInstalled: boolean, editingKind: string | null): boolean {
  return ytdlpInstalled || editingKind === "youtube";
}
