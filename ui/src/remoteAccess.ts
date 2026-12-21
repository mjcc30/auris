// Remote access through Tailscale (#850): types mirroring `GET /api/remote-access`
// (crates/auris-core/src/remote_access.rs) and the pure helpers of the settings
// section. #874 adds the Auris-managed Tailscale binary (install / up / serve
// actions triggered from the panel); the read-only status stays read-only.

import { t } from "./i18n";

export type RemoteState = "not_installed" | "stopped" | "not_published" | "ready";
export type RemoteStepId = "install" | "up" | "serve";

export interface RemoteCommand {
  id: RemoteStepId;
  /** The command line to run (for `install`, the download page). */
  command: string;
  /** The step is already satisfied on this machine. */
  done: boolean;
}

export interface RemoteAccess {
  state: RemoteState;
  /** Address to open, only when `state` is `ready`. */
  url?: string;
  commands: RemoteCommand[];
  https_port: number;
  auris_port: number;
  security: { token_configured: boolean; behind_tls_proxy: boolean };
}

export function stateLabel(state: RemoteState): string {
  switch (state) {
    case "not_installed": return t("Tailscale non installé");
    case "stopped": return t("Tailscale arrêté");
    case "not_published": return t("Pas encore publié");
    case "ready": return t("Prêt");
  }
}

/** `pill` modifier: green when ready, amber while a step is missing. */
export function statePill(state: RemoteState): "ok" | "warn" {
  return state === "ready" ? "ok" : "warn";
}

export function stepLabel(id: RemoteStepId): string {
  switch (id) {
    case "install": return t("Installer Tailscale");
    case "up": return t("Connecter la machine au tailnet");
    case "serve": return t("Publier Auris en HTTPS");
  }
}

/** The address only becomes a link when it is a well-formed https URL. */
export function safeHttpsUrl(url: string | null | undefined): string | null {
  if (!url) return null;
  try {
    const u = new URL(url);
    return u.protocol === "https:" ? url : null;
  } catch {
    return null;
  }
}

export function stepsProgress(commands: RemoteCommand[]): { done: number; total: number; next: RemoteStepId | null } {
  return {
    done: commands.filter((c) => c.done).length,
    total: commands.length,
    next: commands.find((c) => !c.done)?.id ?? null,
  };
}

/** Status of the Tailscale binary Auris can use — GET /api/remote-access/tailscale/status (#874). */
export interface TailscaleStatus {
  installed: boolean;
  version: string | null;
  /** Path actually used. */
  path: string;
  /** Origin: "data" (<data_dir>/bin, managed by Auris) or "path" (PATH). */
  source: "data" | "path";
  /** Path managed by Auris, where the install writes the binaries. */
  managed_path: string;
}

/** Response of POST /api/remote-access/tailscale/install (#874). */
export interface TailscaleInstallResult {
  installed: boolean;
  version?: string | null;
  path?: string;
  release?: string;
  error?: string;
}

/** Response of the up / serve actions (#874). */
export interface TailscaleCommandResult {
  ok: boolean;
  output: string;
  /** Headless auth URL extracted from the output of `tailscale up`. */
  login_url?: string;
  error?: string;
}

/** Status line of the managed binary, worded like the yt-dlp settings row (#874). */
export function managedStatusLine(s: TailscaleStatus): string {
  if (s.installed && s.version) {
    const origin = s.source === "data" ? t("géré par Auris") : "PATH";
    return t("Installé — v{v} ({origin}) : {p}", { v: s.version, origin, p: s.path });
  }
  return t("Non trouvé (cherché : {p}) — « Installer Tailscale » l'installe dans {m}", {
    p: s.path,
    m: s.managed_path,
  });
}

/** State shown by the badge (#880): the read-only probe only looks at PATH, so
 *  a binary managed by Auris must not leave the badge on "not installed". */
export function displayState(state: RemoteState, managed: TailscaleStatus | null): RemoteState {
  return state === "not_installed" && managed?.installed === true ? "stopped" : state;
}

/** The up/serve actions need a Tailscale binary somewhere: the managed one
 *  or any binary the read-only probe found (#874). */
export function canRunActions(managed: TailscaleStatus | null, data: RemoteAccess | null): boolean {
  return managed?.installed === true || (data !== null && data.state !== "not_installed");
}
