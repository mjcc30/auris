// Settings > Music apps (#1087): types mirroring `GET /api/music-apps`
// (crates/auris-core/src/music_apps.rs) and the pure helpers of the section.

import { req } from "./apiHttp";
import { t } from "./i18n";

export type MpdError = "port_in_use" | "unavailable";

export interface MusicApps {
  /** Address of the server on the local network. */
  lan_address: string;
  /** Port the web server listens on. */
  web_port: number;
  mpd: { port: number; listening: boolean; error: MpdError | null };
}

export const fetchMusicApps = () => req<MusicApps>("/api/music-apps");

/** Where the browser reached Auris: the parts of `window.location` used here. */
export type PageAddress = Pick<Location, "protocol" | "hostname" | "port">;

const isLoopback = (host: string) => host === "localhost" || host === "[::1]" || host.startsWith("127.");

/** Host to type in an app: the browser's, unless it only works on the server itself. */
export function appHost(pageHost: string, lanAddress: string | undefined): string {
  return isLoopback(pageHost) && lanAddress ? lanAddress : pageHost;
}

/** An IPv6 address goes between brackets in a URL; `location.hostname` already has them. */
const urlHost = (host: string) => (host.includes(":") && !host.startsWith("[") ? `[${host}]` : host);

/** Server address for a Subsonic app, which adds `/rest` itself. */
export function subsonicUrl(page: PageAddress, lanAddress: string | undefined): string {
  return `${page.protocol}//${urlHost(appHost(page.hostname, lanAddress))}${page.port ? `:${page.port}` : ""}`;
}

/** Description of the DLNA speaker, always plain HTTP on the local network. */
export function dlnaUrl(lanAddress: string, webPort: number): string {
  return `http://${urlHost(lanAddress)}:${webPort}/dlna/desc.xml`;
}

/** The settings only hold the mask of a token, never the token. */
export function hasToken(token: string | null | undefined): boolean {
  return !!token?.trim();
}

export function mpdErrorText(error: MpdError | null, port: number): string | null {
  switch (error) {
    case "port_in_use":
      return t("Le port {port} est déjà utilisé par un autre programme. Libérez-le, puis désactivez et réactivez le serveur.", { port });
    case "unavailable":
      return t("Impossible d'ouvrir le port {port} : voir le journal du serveur.", { port });
    default:
      return null;
  }
}
