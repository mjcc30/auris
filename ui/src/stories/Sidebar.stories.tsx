import type { Meta, StoryObj } from "@storybook/react";
import { fn } from "storybook/test";
import type { Source, SourceHealth } from "../api";
import { Sidebar } from "../components/Sidebar";

const sources: Source[] = [
  { id: "local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "nas", name: "NAS — FLAC", enabled: true, kind: "smb", host: "192.0.2.129" },
  { id: "jamendo", name: "Jamendo", enabled: false, kind: "jamendo" },
];
const health: Record<string, SourceHealth> = {
  local: { source_id: "local", ok: true, latency_ms: 3, bytes_read: 0, detail: "", checked_at: 0 },
  nas: { source_id: "nas", ok: false, latency_ms: null, bytes_read: null, detail: "hôte injoignable 192.0.2.129:445", checked_at: 0 },
};

const meta = {
  title: "1. Composants/Sidebar",
  component: Sidebar,
  parameters: { layout: "fullscreen" },
  decorators: [(Story: React.ComponentType) => <div style={{ height: "100vh" }}><Story /></div>],
} satisfies Meta<typeof Sidebar>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Navigation: Story = {
  args: {
    view: "browse", setView: fn(), open: true, onClose: fn(),
    sources, health, browseSrc: "nas", openSource: fn(),
    system: { name: "auris", version: "0.9.0-beta", git: "v0.9.0-4-g970d363-dirty", build_time: "2026-11-30 21:00 UTC", os: "windows", arch: "x86_64", uptime_secs: 3600, track_count: 1234, source_count: 3, audio_device: "DAC USB" },
    stats: { artists: 42, albums: 87, tracks: 1234, playtime_secs: 144000 },
    upnpDevs: [{ friendly_name: "Synology DS918+", location: "192.0.2.130:8200", base_url: "", content_directory_control: "" }],
    upnpScanning: false, onScanUpnp: fn(), onOpenUpnp: fn(),
    alarms: null, onOpenPower: fn(),
  },
};
