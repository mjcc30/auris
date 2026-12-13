// Carte Réglages > Bluetooth (#34) + marqueur BT dans la barre de lecture.
// Rendu via react-dom/server (markup statique) : pas besoin de DOM, les
// effets (polling /api/bluetooth/status) ne tournent pas en rendu statique.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { AudioDevice, Settings } from "../api";
import { deviceOptionLabel } from "../components/PlayerBar";

import { BluetoothCard } from "./Settings";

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

describe("deviceOptionLabel — marqueur BT (#34)", () => {
  it("marque les sorties Bluetooth, pas les DAC classiques", () => {
    const dac: AudioDevice = { name: "DAC USB", is_default: true, sample_rates: [44100], supports_i24: true, supports_f32: true, max_channels: 2 };
    const bt: AudioDevice = { name: "Eris Sub 8BT", is_default: false, sample_rates: [44100], supports_i24: false, supports_f32: true, max_channels: 2, is_bluetooth: true };
    expect(deviceOptionLabel(bt)).toBe("Eris Sub 8BT (BT)");
    expect(deviceOptionLabel(dac)).toBe("DAC USB ★ (DoP)");
    expect(deviceOptionLabel({ ...bt, is_default: true, supports_i24: true })).toBe("Eris Sub 8BT ★ (DoP) (BT)");
  });
});
