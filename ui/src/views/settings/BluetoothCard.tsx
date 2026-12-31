import { useCallback, useEffect, useState } from "react";
import { Icon } from "../../Icon";
import { api, type BluetoothSettings, type BtStatus, type Settings } from "../../api";
import { Switch } from "../../components/Switch";
import { t } from "../../i18n";
import { SetRow, type UpdateSettingsFn } from "./primitives";
import type { Say } from "../../components/Toast";

// Bluetooth A2DP audio output card (BlueZ bluetoothctl / OS audio endpoints, #34).
export function BluetoothCard({ settings, updateSettings, say }: {
  settings: Settings;
  updateSettings: UpdateSettingsFn;
  say: Say;
}) {
  const bt = settings.bluetooth;
  const [st, setSt] = useState<BtStatus | null>(null);
  const [busy, setBusy] = useState("");
  const load = useCallback(() => { api.bluetoothStatus().then(setSt).catch(() => { }); }, []);
  useEffect(() => {
    load();
    const iv = setInterval(load, 5000);
    return () => clearInterval(iv);
  }, [load]);
  const set = <K extends keyof BluetoothSettings>(k: K, v: BluetoothSettings[K]) =>
    updateSettings((s) => ({ ...s, bluetooth: { ...s.bluetooth, [k]: v } }));
  const run = async (label: string, fn: () => Promise<BtStatus>) => {
    setBusy(label);
    try { setSt(await fn()); say(`${label} OK`); }
    catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setBusy(""); load(); }
  };
  const useOutput = async (mac: string) => {
    setBusy(mac);
    try { await api.bluetoothOutput(mac); say(`${t("Utiliser comme sortie")} OK`); }
    catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setBusy(""); load(); }
  };

  const mgmt = !st
    ? t("Chargement…")
    : !st.available
      ? st.management === "os"
        ? "Gestion Bluetooth par le système : appairez dans les réglages de l'OS, les périphériques connectés apparaissent comme sorties audio (barre de lecture)."
        : "bluetoothctl introuvable — installez bluez (Linux) ou définissez AURIS_BLUETOOTHCTL_BIN."
      : `bluetoothctl ${st.version} · adaptateur ${st.adapter_on ? "allumé" : "éteint"}`;

  return (
    <section className="set-card">
      <h2>{t("Bluetooth")} — {t("Sortie audio")}</h2>
      <SetRow label={t("Sortie Bluetooth")} desc="Sortir le son vers un casque / une enceinte Bluetooth (profil A2DP).">
        <Switch checked={bt.enabled} label={t("Sortie Bluetooth")} onChange={(v) => set("enabled", v)} />
      </SetRow>
      <SetRow label={t("Reconnexion automatique")} desc="Reconnecter au démarrage les appareils Bluetooth de confiance (Linux/BlueZ).">
        <Switch checked={bt.auto_connect} label={t("Reconnexion automatique")} onChange={(v) => set("auto_connect", v)} />
      </SetRow>
      <SetRow label={t("Périphérique préféré")} desc="MAC (AA:BB:CC:DD:EE:FF, Linux) ou fragment du nom (Windows). Vide = aucun.">
        <input type="text" value={bt.preferred} placeholder="AA:BB:CC:DD:EE:FF" style={{ width: 220 }}
          onChange={(e) => set("preferred", e.target.value)} />
      </SetRow>
      <SetRow label={t("État")} desc={mgmt}>
        <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
          {st && (
            <span className={`pill ${st.error ? "warn" : st.available ? "ok" : ""}`}>
              {st.available ? (st.adapter_on ? t("Adaptateur allumé") : t("Adaptateur éteint")) : t("Indisponible")}
            </span>
          )}
          <button className="btn sm" disabled={!bt.enabled || !st?.available || busy !== ""}
            onClick={() => run(st?.scanning ? t("Arrêter le scan") : t("Rechercher des appareils"), () => api.bluetoothScan(!st?.scanning))}>
            <Icon name="search" size={16} /> {st?.scanning ? t("Arrêter le scan") : t("Rechercher des appareils")}
          </button>
        </div>
      </SetRow>
      {st && st.found.length > 0 && (
        <SetRow label={t("Appareils détectés")} desc="Résultats du dernier scan Bluetooth.">
          <div style={{ display: "flex", flexDirection: "column", gap: 4, alignItems: "flex-end" }}>
            {st.found.map((d) => (
              <div key={d.mac} style={{ display: "flex", gap: 8, alignItems: "center" }}>
                <span>{d.name || d.mac}</span>
                <button className="btn sm" disabled={busy !== ""} onClick={() => run(t("Appairer"), () => api.bluetoothPair(d.mac))}>{t("Appairer")}</button>
              </div>
            ))}
          </div>
        </SetRow>
      )}
      {st && st.devices.length > 0 && (
        <SetRow label={t("Appareils connus")} desc="Appareils appairés (BlueZ).">
          <div style={{ display: "flex", flexDirection: "column", gap: 4, alignItems: "flex-end" }}>
            {st.devices.map((d) => (
              <div key={d.mac} style={{ display: "flex", gap: 6, alignItems: "center", flexWrap: "wrap", justifyContent: "flex-end" }}>
                <span>{d.name || d.mac}{d.audio ? " · A2DP" : ""}</span>
                {d.connected && <span className="pill ok">{t("Connecté")}</span>}
                {d.trusted && <span className="pill">{t("Fiable")}</span>}
                {d.connected && d.audio && (
                  <button className="btn sm" disabled={busy !== ""} onClick={() => useOutput(d.mac)}>{t("Utiliser comme sortie")}</button>
                )}
                {d.connected
                  ? <button className="btn sm" disabled={busy !== ""} onClick={() => run(t("Déconnecter"), () => api.bluetoothDisconnect(d.mac))}>{t("Déconnecter")}</button>
                  : <button className="btn sm" disabled={busy !== ""} onClick={() => run(t("Connecter"), () => api.bluetoothConnect(d.mac))}>{t("Connecter")}</button>}
                <button className="btn sm" disabled={busy !== ""} onClick={() => run(t("Confiance"), () => api.bluetoothTrust(d.mac, !d.trusted))}>
                  {d.trusted ? t("Retirer la confiance") : t("Confiance")}
                </button>
                <button className="btn danger sm" disabled={busy !== ""} onClick={() => run(t("Oublier"), () => api.bluetoothRemove(d.mac))}>{t("Oublier")}</button>
              </div>
            ))}
          </div>
        </SetRow>
      )}
      {st && st.bt_outputs.length > 0 && (
        <SetRow label={t("Sorties Bluetooth")} desc="Sorties audio Bluetooth connectées (aussi dans la barre de lecture).">
          <div style={{ display: "flex", flexDirection: "column", gap: 4, alignItems: "flex-end" }}>
            {st.bt_outputs.map((o) => (
              <div key={o.name} style={{ display: "flex", gap: 8, alignItems: "center" }}>
                <span>{o.name}</span>
                {o.mac && (
                  <button className="btn sm" disabled={busy !== ""} onClick={() => useOutput(o.mac!)}>{t("Utiliser comme sortie")}</button>
                )}
              </div>
            ))}
          </div>
        </SetRow>
      )}
    </section>
  );
}
