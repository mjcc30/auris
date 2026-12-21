import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { RemoteAccess, TailscaleStatus } from "../../remoteAccess";

import { RemoteAccessPanel } from "./RemoteAccessCard";

const base: RemoteAccess = {
  state: "not_installed",
  commands: [
    { id: "install", command: "https://tailscale.com/download", done: false },
    { id: "up", command: "tailscale up", done: false },
    { id: "serve", command: "tailscale serve --bg --https=443 http://127.0.0.1:3000", done: false },
  ],
  https_port: 443,
  auris_port: 3000,
  security: { token_configured: true, behind_tls_proxy: false },
};

const render = (data: RemoteAccess | null, extra: Partial<Parameters<typeof RemoteAccessPanel>[0]> = {}) =>
  renderToStaticMarkup(
    <RemoteAccessPanel data={data} error={null} busy={false} behindTlsProxy={false}
      onRefresh={() => {}} onCopy={() => {}} onToggleProxy={() => {}} onOpenToken={() => {}}
      managed={null} canAct={false} actionBusy="" loginUrl={null} actionOutput={null}
      onInstall={() => {}} onConfigure={() => {}} {...extra} />,
  );

const managedInstalled: TailscaleStatus = {
  installed: true, version: "1.106.7", path: "/data/auris/bin/tailscale",
  source: "data", managed_path: "/data/auris/bin/tailscale",
};
const managedMissing: TailscaleStatus = {
  installed: false, version: null, path: "tailscale",
  source: "path", managed_path: "/data/auris/bin/tailscale",
};

describe("RemoteAccessPanel (#850)", () => {
  it("shows the not-installed state with the three steps to do", () => {
    const html = render(base);
    expect(html).toContain("Tailscale non installé");
    expect(html).toContain("pill warn");
    expect(html).toContain("Installer Tailscale");
    expect(html).toContain("tailscale up");
    expect(html).toContain("tailscale serve --bg --https=443 http://127.0.0.1:3000");
    // numbered list, one Copy button per step, no step ticked
    expect(html).toContain("<ol");
    expect(html.match(/Copier la commande/g)?.length).toBe(3);
    expect(html).not.toContain("checked");
  });

  it("shows the stopped state with the first step ticked", () => {
    const html = render({
      ...base, state: "stopped",
      commands: base.commands.map((c) => (c.id === "install" ? { ...c, done: true } : c)),
    });
    expect(html).toContain("Tailscale arrêté");
    expect(html.match(/checked/g)?.length).toBe(1);
  });

  it("shows the not-published state with two steps ticked and the proposed port", () => {
    const html = render({
      ...base, state: "not_published", https_port: 8443,
      commands: [
        { id: "install", command: "https://tailscale.com/download", done: true },
        { id: "up", command: "tailscale up", done: true },
        { id: "serve", command: "tailscale serve --bg --https=8443 http://127.0.0.1:3000", done: false },
      ],
    });
    expect(html).toContain("Pas encore publié");
    expect(html.match(/checked/g)?.length).toBe(2);
    expect(html).toContain("--https=8443");
  });

  it("shows the ready state with a clickable https address", () => {
    const html = render({
      ...base, state: "ready", url: "https://box.tail1234.ts.net",
      commands: base.commands.map((c) => ({ ...c, done: true })),
    });
    expect(html).toContain("Prêt");
    expect(html).toContain("pill ok");
    expect(html).toContain('href="https://box.tail1234.ts.net"');
    expect(html).toContain('rel="noopener noreferrer"');
    expect(html.match(/checked/g)?.length).toBe(3);
  });

  it("never links an address that is not https", () => {
    const html = render({ ...base, state: "ready", url: "javascript:alert(1)" });
    expect(html).not.toContain("javascript:");
  });

  it("warns when no access token is configured, with a link to the setting", () => {
    const html = render({ ...base, security: { token_configured: false, behind_tls_proxy: false } });
    expect(html).toContain("À surveiller");
    expect(html).toContain("Configurer le jeton d&#x27;accès");
    expect(render(base)).not.toContain("À surveiller");
  });

  it("offers the behind_tls_proxy checkbox, checked from the setting", () => {
    const off = render(base);
    expect(off).toContain("HTTPS terminé par un proxy (Tailscale serve)");
    const on = render(base, { behindTlsProxy: true });
    expect(on.match(/checked/g)?.length).toBe(1);
  });

  it("mentions Funnel only inside the warning and never offers to run a command", () => {
    const html = render(base);
    expect(html.match(/[Ff]unnel/g)?.length).toBe(1);
    expect(html).not.toMatch(/Exécuter|Lancer|Run /);
  });

  it("shows loading and error states, always with a refresh button", () => {
    expect(render(null)).toContain("Chargement…");
    const err = render(null, { error: "boom" });
    expect(err).toContain("boom");
    expect(err).toContain("Actualiser");
    expect(render(base)).toContain("Actualiser");
  });

  it("shows the managed binary status and the install button (#874)", () => {
    const html = render(base, { managed: managedMissing, canAct: false });
    expect(html).toContain("Non trouvé (cherché : tailscale)");
    expect(html).toContain("Installer Tailscale");
    expect(html).toContain("/data/auris/bin/tailscale");
  });

  it("shows the installed version and path of the managed binary (#874)", () => {
    const html = render(base, { managed: managedInstalled, canAct: true });
    expect(html).toContain("Installé — v1.106.7 (géré par Auris) : /data/auris/bin/tailscale");
  });

  it("offers one primary Configure button and no granular buttons (#880)", () => {
    const html = render(base, { managed: managedInstalled, canAct: true });
    expect(html).toContain("Configurer Tailscale");
    expect(html).not.toContain("Connecter au tailnet");
    expect(html).not.toContain("Publier en HTTPS");
    expect(html).toContain("btn primary");
    const disabled = html.match(/<button[^>]*disabled[^>]*>/g) ?? [];
    expect(disabled.length).toBe(0);
    // manual command lines stay as a documentary fallback
    expect(html).toContain("tailscale up");
  });

  it("places Configure after the Install button (#880)", () => {
    const html = render(base, { managed: managedInstalled, canAct: true });
    expect(html.indexOf("Installer Tailscale")).toBeLessThan(html.indexOf("Configurer Tailscale"));
  });

  it("disables Configure without any binary (#880)", () => {
    const html = render(base, { managed: managedMissing, canAct: false });
    const btn = html.split("<button").find((b) => b.includes("Configurer Tailscale"));
    expect(btn).toContain("disabled");
  });

  it("disables Configure once Auris is published (#880)", () => {
    const html = render({ ...base, state: "ready", url: "https://box.tail1234.ts.net" },
      { managed: managedInstalled, canAct: true });
    expect(html).toContain("Tailscale configuré");
    expect(html).not.toContain("Configurer Tailscale");
  });

  it("badge follows the managed binary when PATH has none (#880)", () => {
    const html = render(base, { managed: managedInstalled, canAct: true });
    expect(html).not.toContain("Tailscale non installé");
    expect(html).toContain("Tailscale arrêté");
  });

  it("tells that the flow waits for the login and continues by itself (#880)", () => {
    const html = render(base, { managed: managedInstalled, canAct: true, loginUrl: "https://login.tailscale.com/a/x" });
    expect(html).toContain("la publication HTTPS suivra automatiquement");
  });

  it("shows the headless login URL as an https link after « up » (#874)", () => {
    const html = render(base, {
      managed: managedInstalled, canAct: true,
      loginUrl: "https://login.tailscale.com/a/abc123",
    });
    expect(html).toContain('href="https://login.tailscale.com/a/abc123"');
    expect(html).toContain('target="_blank"');
    expect(html).toContain("Ouvrez cette URL");
  });

  it("never links a login URL that is not https (#874)", () => {
    const html = render(base, {
      managed: managedInstalled, canAct: true, loginUrl: "javascript:alert(1)",
    });
    expect(html).not.toContain("javascript:");
  });

  it("shows the output of a failed action (#874)", () => {
    const html = render(base, { managed: managedInstalled, canAct: true, actionOutput: "boom" });
    expect(html).toContain("boom");
  });
});
