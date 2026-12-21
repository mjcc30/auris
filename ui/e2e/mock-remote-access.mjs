// #850 — body of GET /api/remote-access for the e2e mock, one per Tailscale
// state (not_installed | stopped | not_published | ready). Same contract as
// crates/auris-core/src/remote_access.rs. The state is switched from a test
// with POST /api/__test/remote-access {state}.

export const REMOTE_STATES = ["not_installed", "stopped", "not_published", "ready"];
export const REMOTE_DEFAULT = "not_published";

const AURIS_PORT = 3000;

export function remoteAccessBody(state, settings) {
  // 443 is taken by another service in the default scenario, so 8443 is proposed.
  const httpsPort = state === "not_published" ? 8443 : 443;
  const installed = state !== "not_installed";
  const running = state === "not_published" || state === "ready";
  const body = {
    state,
    commands: [
      { id: "install", command: "https://tailscale.com/download", done: installed },
      { id: "up", command: "tailscale up", done: running },
      { id: "serve", command: `tailscale serve --bg --https=${httpsPort} http://127.0.0.1:${AURIS_PORT}`, done: state === "ready" },
    ],
    https_port: httpsPort,
    auris_port: AURIS_PORT,
    security: {
      token_configured: !!settings.system.access_token,
      behind_tls_proxy: !!settings.system.behind_tls_proxy,
    },
  };
  if (state === "ready") body.url = "https://auris-mock.tailnet-mock.ts.net";
  return body;
}

// #874 — Auris-managed Tailscale binary (status/install/up/serve), same
// contract as crates/auris-sources/src/tailscale and the auris-web routes.
export const TAILSCALE_LOGIN_URL = "https://login.tailscale.com/a/mock874";

export function tailscaleStatusBody(installed) {
  return installed
    ? { installed: true, version: "1.106.7", path: "/data/auris/bin/tailscale", source: "data", managed_path: "/data/auris/bin/tailscale" }
    : { installed: false, version: null, path: "tailscale", source: "path", managed_path: "/data/auris/bin/tailscale" };
}
