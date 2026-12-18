// #771 — PowerModal distinguishes restarting the Auris service from rebooting
// or shutting down the host device, and surfaces backend errors instead of
// claiming success.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { PowerModal, runPowerRequest } from "./PowerModal";

describe("PowerModal (#771)", () => {
  it("renders distinct Auris service restart and host device power actions", () => {
    const html = renderToStaticMarkup(<PowerModal onClose={() => {}} say={() => {}} />);
    expect(html).toContain("Options d&#x27;alimentation");
    expect(html).toContain("Redémarrer Auris");
    expect(html).toContain("Redémarrer l&#x27;appareil");
    expect(html).toContain("Éteindre l&#x27;appareil");
    expect(html).toContain("Annuler");
    expect(html).toContain('role="dialog"');
  });

  it("propagates service restart ok=false as an error", async () => {
    const client = {
      updateRestart: vi.fn().mockResolvedValue({ ok: false, message: "sudo: a password is required" }),
      reboot: vi.fn(),
      shutdown: vi.fn(),
    };
    await expect(runPowerRequest("service", client)).rejects.toThrow("sudo: a password is required");
    expect(client.updateRestart).toHaveBeenCalledTimes(1);
    expect(client.reboot).not.toHaveBeenCalled();
  });

  it("returns the service restart message when ok=true", async () => {
    const client = {
      updateRestart: vi.fn().mockResolvedValue({ ok: true, message: "service auris redémarré" }),
      reboot: vi.fn(),
      shutdown: vi.fn(),
    };
    await expect(runPowerRequest("service", client)).resolves.toBe("service auris redémarré");
  });

  it("propagates host reboot and shutdown HTTP errors instead of succeeding", async () => {
    const client = {
      updateRestart: vi.fn(),
      reboot: vi.fn().mockRejectedValue(new Error("Call to Reboot failed: Access denied")),
      shutdown: vi.fn().mockRejectedValue(new Error("shutdown: permission denied")),
    };
    await expect(runPowerRequest("reboot", client)).rejects.toThrow("Access denied");
    await expect(runPowerRequest("shutdown", client)).rejects.toThrow("permission denied");
  });

  it("returns explicit host toast messages on reboot and shutdown success", async () => {
    const client = {
      updateRestart: vi.fn(),
      reboot: vi.fn().mockResolvedValue({ ok: true }),
      shutdown: vi.fn().mockResolvedValue({ ok: true }),
    };
    await expect(runPowerRequest("reboot", client)).resolves.toBe("Redémarrage de l'appareil demandé");
    await expect(runPowerRequest("shutdown", client)).resolves.toBe("Extinction de l'appareil demandée");
  });
});
