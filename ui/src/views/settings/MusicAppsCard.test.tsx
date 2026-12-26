import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { MusicApps } from "../../musicApps";
import { MusicAppsPanel } from "./MusicAppsCard";

const apps: MusicApps = { lan_address: "192.0.2.20",web_port: 3000, mpd: { port: 6601, listening: true, error: null } };

function render(props: Partial<Parameters<typeof MusicAppsPanel>[0]> = {}) {
  return renderToStaticMarkup(
    <MusicAppsPanel apps={apps} page={{ protocol: "http:", hostname: "localhost", port: "3000" }} token="********"
      deviceName="Salon" switches={{ subsonic_server: true, mpd_server: true, dlna_renderer: true }}
      onSwitch={() => {}} onCopy={() => {}} onOpenToken={() => {}} {...props} />,
  );
}

describe("Settings > Music apps (#1087)", () => {
  it("shows the three servers with their switch and real address", () => {
    const html = render();
    expect(html.match(/role="switch"/g)).toHaveLength(3);
    expect(html).toContain("http://192.0.2.20:3000");
    expect(html).toContain(">6601<");
    expect(html).toContain("http://192.0.2.20:3000/dlna/desc.xml");
    expect(html).toContain("Salon");
    for (const app of ["Symfonium, Tempus, Chora, Outro", "M.A.L.P. et les autres apps MPD", "BubbleUPnP"]) {
      expect(html).toContain(app);
    }
    expect(html).not.toMatch(/DSub|Ultrasonic|Strawberry|MPDroid|Cantata/);
    expect(html).not.toContain("lecture seule");
  });

  it("warns without a token, and never shows one", () => {
    expect(render()).not.toContain("ma-warn");
    expect(render()).not.toContain("********");
    const open = render({ token: null });
    expect(open).toContain("ma-warn");
    expect(open).toContain("tout appareil du réseau");
  });

  it("tells a port taken by another program", () => {
    const html = render({ apps: { ...apps, mpd: { port: 6601, listening: false, error: "port_in_use" } } });
    expect(html).toContain('role="alert"');
    expect(html).toContain("autre programme");
    expect(render()).not.toContain('role="alert"');
  });
});
