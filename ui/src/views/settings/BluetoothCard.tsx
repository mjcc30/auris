import { useCallback, useEffect, useState } from "react";
import { Icon } from "../../Icon";
import { api, type BluetoothSettings, type BtDevice, type BtStatus, type Settings } from "../../api";
import { Switch } from "../../components/Switch";
import { t } from "../../i18n";
import { SetRow, type UpdateSettingsFn } from "./primitives";
import type { Say } from "../../components/Toast";

/** State of the adapter and the scan button. Only a powered adapter is green (#1107). */
export function BluetoothStateRow({ st, enabled, busy, onScan }: {
  st: BtStatus | null;
  enabled: boolean;
  busy: boolean;
  onScan: () => void;
}) {
  const state = st?.available ? st.adapter_state : null;
  const dead = state === "blocked" || state === "hard_blocked" || state === "absent"; // a scan cannot work
  const pill = {
    on: t("Adaptateur allumé"),
    off: t("Adaptateur éteint"),
    blocked: t("Bloqué par le système"),
    hard_blocked: t("Bloqué par un interrupteur"),
    absent: t("Aucun adaptateur"),
    unknown: t("État inconnu"),
  };

  let desc: React.ReactNode = t("Chargement…");
  if (st && !state) {
    desc = st.management === "os"
      ? t("Gestion Bluetooth par le système : appairez dans les réglages de l'OS, les périphériques connectés apparaissent comme sorties audio (barre de lecture).")
      : t("bluetoothctl introuvable — installez bluez (Linux) ou définissez AURIS_BLUETOOTHCTL_BIN.");
  } else if (state === "blocked") {
    desc = (
      <>
        {t("Le système bloque la radio Bluetooth. Lancez une fois cette commande sur la machine d'Auris, puis réessayez :")}
        {" "}<code style={{ userSelect: "all" }}>sudo rfkill unblock bluetooth</code>
      </>
    );
  } else if (state === "hard_blocked") {
    desc = t("Un interrupteur ou un bouton bloque la radio Bluetooth sur la machine d'Auris. Réactivez la radio avec lui, puis réessayez.");
  } else if (state === "absent") {
    desc = t("Aucun adaptateur Bluetooth sur la machine d'Auris.");
  } else if (state === "unknown") {
    desc = t("Le service Bluetooth ne répond pas : vérifiez que bluetoothd tourne.");
  } else if (st && state) {
    desc = `bluetoothctl ${st.version} · ${pill[state]}`;
  }

  return (
    <SetRow label={t("État")} desc={desc}>
      <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
        {st && (
          <span className={`pill ${state === "on" ? "ok" : state === "off" ? "" : state || st.error ? "warn" : ""}`}>
            {state ? pill[state] : t("Indisponible")}
          </span>
        )}
        <button className="btn sm" disabled={!enabled || !state || dead || busy} onClick={onScan}>
          <Icon name="search" size={16} /> {st?.scanning ? t("Arrêter le scan") : t("Rechercher des appareils")}
        </button>
      </div>
    </SetRow>
  );
}

/** Our devices (paired, trusted or connected) and those only seen nearby (#1107). */
export function splitDevices({ devices, found }: Pick<BtStatus, "devices" | "found">) {
  const mine = (d: BtDevice) => d.paired || d.trusted || d.connected;
  const known = new Set(devices.map((d) => d.mac));
  return {
    ours: devices.filter(mine),
    nearby: [...devices.filter((d) => !mine(d)), ...found.filter((d) => !known.has(d.mac))],
  };
}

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

  const { ours, nearby } = splitDevices(st ?? { devices: [], found: [] });

  return (
    <section className="set-card">
      <h2>{t("Bluetooth")} — {t("Sortie audio")}</h2>
      <SetRow label={t("Sortie Bluetooth")} desc={t("Sortir le son vers un casque / une enceinte Bluetooth (profil A2DP).")}>
        <Switch checked={bt.enabled} label={t("Sortie Bluetooth")} onChange={(v) => set("enabled", v)} />
      </SetRow>
      <SetRow label={t("Reconnexion automatique")} desc={t("Reconnecter au démarrage les appareils Bluetooth de confiance (Linux/BlueZ).")}>
        <Switch checked={bt.auto_connect} label={t("Reconnexion automatique")} onChange={(v) => set("auto_connect", v)} />
      </SetRow>
      <SetRow label={t("Périphérique préféré")} desc={t("MAC (AA:BB:CC:DD:EE:FF, Linux) ou fragment du nom (Windows). Vide = aucun.")}>
        <input type="text" value={bt.preferred} placeholder="AA:BB:CC:DD:EE:FF" style={{ width: 220 }}
          onChange={(e) => set("preferred", e.target.value)} />
      </SetRow>
      <BluetoothStateRow st={st} enabled={bt.enabled} busy={busy !== ""}
        onScan={() => run(st?.scanning ? t("Arrêter le scan") : t("Rechercher des appareils"), () => api.bluetoothScan(!st?.scanning))} />
      {nearby.length > 0 && (
        <SetRow label={t("Appareils détectés")} desc={t("Résultats du dernier scan Bluetooth.")}>
          <div style={{ display: "flex", flexDirection: "column", gap: 4, alignItems: "flex-end" }}>
            {nearby.map((d) => (
              <div key={d.mac} style={{ display: "flex", gap: 8, alignItems: "center" }}>
                <span>{d.name || d.mac}</span>
                <button className="btn sm" disabled={busy !== ""} onClick={() => run(t("Appairer"), () => api.bluetoothPair(d.mac))}>{t("Appairer")}</button>
              </div>
            ))}
          </div>
        </SetRow>
      )}
      {ours.length > 0 && (
        <SetRow label={t("Appareils connus")} desc={t("Appareils appairés (BlueZ).")}>
          <div style={{ display: "flex", flexDirection: "column", gap: 4, alignItems: "flex-end" }}>
            {ours.map((d) => (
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
        <SetRow label={t("Sorties Bluetooth")} desc={t("Sorties audio Bluetooth connectées (aussi dans la barre de lecture).")}>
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
