// Carte Réglages > Bluetooth (#34) + marqueur BT dans la barre de lecture.
// Rendu via react-dom/server (markup statique) : pas besoin de DOM, les
// effets (polling /api/bluetooth/status) ne tournent pas en rendu statique.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { AudioDevice, BtDevice, BtStatus, Settings } from "../api";
import { deviceOptionLabel } from "../components/PlayerBar";

import { BluetoothCard } from "./Settings";
import { BluetoothStateRow, splitDevices } from "./settings/BluetoothCard";

const settings = {
  bluetooth: { enabled: true, auto_connect: true, preferred: "58:4C:9A:01:02:03" },
} as unknown as Settings;

function renderCard(): string {
  return renderToStaticMarkup(
    <BluetoothCard settings={settings} updateSettings={async (fn) => { fn(settings); }} say={() => {}} />
  );
}

describe("BluetoothCard (#34)", () => {
  it("affiche la section Bluetooth avec les réglages", () => {
    const html = renderCard();
    expect(html).toContain("Bluetooth");
    expect(html).toContain("AA:BB:CC:DD:EE:FF"); // placeholder MAC préféré
    expect(html).toContain("58:4C:9A:01:02:03"); // valeur préférée rendue
  });
});

describe("BluetoothStateRow: adapter state (#1107)", () => {
  const status = (adapter_state: BtStatus["adapter_state"], more: Partial<BtStatus> = {}): BtStatus => ({
    available: true, version: "5.82", management: "bluetoothctl", os: "linux", adapter_on: adapter_state === "on",
    adapter_state, scanning: false, devices: [], found: [], bt_outputs: [], log: [], error: null, ...more,
  });
  const row = (st: BtStatus) => renderToStaticMarkup(<BluetoothStateRow st={st} enabled busy={false} onScan={() => {}} />);

  it("is green only when the adapter is on", () => {
    expect(row(status("on"))).toContain("pill ok");
    expect(row(status("on"))).toContain("bluetoothctl 5.82");
    for (const state of ["off", "blocked", "absent", "unknown"] as const) {
      expect(row(status(state, { error: state === "off" ? null : "why" }))).not.toContain("pill ok");
    }
  });

  it("gives the command when the system blocks the radio", () => {
    const html = row(status("blocked", { error: "why" }));
    expect(html).toContain("sudo rfkill unblock bluetooth");
    expect(html).toContain("Bloqué par le système");
    expect(row(status("off"))).not.toContain("rfkill");
  });

  it("does not promise the command for a hardware switch", () => {
    const html = row(status("hard_blocked", { error: "why" }));
    expect(html).toContain("interrupteur");
    expect(html).not.toContain("rfkill");
    expect(html).toContain("pill warn");
    expect(html).toMatch(/<button[^>]*disabled=""/);
  });

  it("offers a scan only when it can work", () => {
    const disabled = /<button[^>]*disabled=""/;
    expect(row(status("on"))).not.toMatch(disabled);
    expect(row(status("off"))).not.toMatch(disabled);
    expect(row(status("unknown"))).not.toMatch(disabled);
    expect(row(status("blocked"))).toMatch(disabled);
    expect(row(status("absent"))).toMatch(disabled);
  });

  it("says when there is no adapter or no service", () => {
    expect(row(status("absent"))).toContain("Aucun adaptateur Bluetooth");
    expect(row(status("unknown"))).toContain("bluetoothd");
  });
});

describe("splitDevices: ours and the neighbours' (#1107)", () => {
  const device = (mac: string, more: Partial<BtDevice> = {}): BtDevice => ({
    mac, name: mac, paired: false, trusted: false, connected: false, audio: false, output_name: null, ...more,
  });
  const macs = (list: BtDevice[]) => list.map((d) => d.mac);

  it("keeps a device only seen nearby out of our devices", () => {
    const { ours, nearby } = splitDevices({
      devices: [device("paired", { paired: true }), device("trusted", { trusted: true }), device("linked", { connected: true }), device("neighbour")],
      found: [device("paired"), device("neighbour"), device("new")],
    });
    expect(macs(ours)).toEqual(["paired", "trusted", "linked"]);
    expect(macs(nearby)).toEqual(["neighbour", "new"]);
  });
});

describe("deviceOptionLabel — marqueur BT (#34)", () => {
  it("marque les sorties Bluetooth, pas les DAC classiques", () => {
    const dac: AudioDevice = { name: "DAC USB", is_default: true, sample_rates: [44100], supports_i24: true, supports_f32: true, max_channels: 2 };
    const bt: AudioDevice = { name: "Eris Sub 8BT", is_default: false, sample_rates: [44100], supports_i24: false, supports_f32: true, max_channels: 2, is_bluetooth: true };
    expect(deviceOptionLabel(bt)).toBe("Eris Sub 8BT (BT)");
    expect(deviceOptionLabel(dac)).toBe("DAC USB ★ (DoP)");
    expect(deviceOptionLabel({ ...bt, is_default: true, supports_i24: true })).toBe("Eris Sub 8BT ★ (DoP) (BT)");
  });
});
