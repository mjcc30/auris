import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { RemoteAccess } from "../../remoteAccess";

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
      onRefresh={() => {}} onCopy={() => {}} onToggleProxy={() => {}} onOpenToken={() => {}} {...extra} />,
  );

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
});
