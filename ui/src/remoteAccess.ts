// Remote access through Tailscale (#850): types mirroring `GET /api/remote-access`
// (crates/auris-core/src/remote_access.rs) and the pure helpers of the settings
// section. Read-only: nothing here runs a command.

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
