import { useCallback, useEffect, useRef, useState } from "react";
import { Icon } from "../../Icon";
import { api, fmtBytes, type Settings, type ShareLink } from "../../api";
import { SecretInput } from "../../components/SecretInput";
import { StreamOrderList } from "../../components/StreamOrderList";
import { Switch } from "../../components/Switch";
import { t } from "../../i18n";
import { NetInterfaces, SetRow, type SettingsSection, type ShowFn, type UpdateSettingsFn } from "./primitives";

export function useIntegrationsNetworkSections({
  settings,
  updateSettings,
  say,
  show,
}: {
  settings: Settings | null;
  updateSettings: UpdateSettingsFn;
  say: (m: string) => void;
  show: ShowFn;
}): {
  sections: SettingsSection[];
  shares: ShareLink[];
  loadShares: () => void;
} {
  const [busy, setBusy] = useState("");
  const [davBase, setDavBase] = useState("");
  const [davFile, setDavFile] = useState("");
  const [davUser, setDavUser] = useState("");
  const [davPass, setDavPass] = useState("");
  const fileRef = useRef<HTMLInputElement | null>(null);
  const lfToken = useRef<string | null>(null);
  const [shares, setShares] = useState<ShareLink[]>([]);

  const loadShares = useCallback(() => { api.listShares().then(setShares).catch(() => { }); }, []);
  useEffect(() => { loadShares(); }, [loadShares]);

  if (!settings) return { sections: [], shares, loadShares };

  const { network: nw, sources: so, lastfm: lf, listenbrainz: lb, discord: dc, musicbrainz: mb } = settings;

  const setNetwork = <K extends keyof Settings["network"]>(k: K, v: Settings["network"][K]) =>
    updateSettings((s) => ({ ...s, network: { ...s.network, [k]: v } }));
  const setSources = <K extends keyof Settings["sources"]>(k: K, v: Settings["sources"][K]) =>
    updateSettings((s) => ({ ...s, sources: { ...s.sources, [k]: v } }));
  const setLastfm = <K extends keyof Settings["lastfm"]>(k: K, v: Settings["lastfm"][K]) =>
    updateSettings((s) => ({ ...s, lastfm: { ...s.lastfm, [k]: v } }));
  const setLb = <K extends keyof Settings["listenbrainz"]>(k: K, v: Settings["listenbrainz"][K]) =>
    updateSettings((s) => ({ ...s, listenbrainz: { ...s.listenbrainz, [k]: v } }));
  const setDiscord = <K extends keyof Settings["discord"]>(k: K, v: Settings["discord"][K]) =>
    updateSettings((s) => ({ ...s, discord: { ...s.discord, [k]: v } }));
  const setMb = <K extends keyof Settings["musicbrainz"]>(k: K, v: Settings["musicbrainz"][K]) =>
    updateSettings((s) => ({ ...s, musicbrainz: { ...s.musicbrainz, [k]: v } }));

  const downloadBackup = async () => {
    setBusy("backup");
    try {
      const blob = await api.backup();
      const a = document.createElement("a");
      a.href = URL.createObjectURL(blob);
      a.download = `auris-backup-${new Date().toISOString().replace(/[:T]/g, "-").slice(0, 19)}.zip`;
      a.click();
      URL.revokeObjectURL(a.href);
      say("Sauvegarde téléchargée");
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  const restoreFile = async (f: File) => {
    if (!window.confirm(`Restaurer la sauvegarde « ${f.name} » ? Réglages, favoris, playlists, historique et partages actuels seront remplacés.`)) return;
    setBusy("restore");
    try {
      const r = await api.restore(f);
      say(`Sauvegarde restaurée (${r.files} fichiers)`);
      setTimeout(() => window.location.reload(), 800);
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  const pushWebdav = async () => {
    setBusy("dav-push");
    try {
      const r = await api.backupWebdav({ url: davBase.trim(), user: davUser.trim() || undefined, password: davPass || undefined }); // ggignore - form field, not a secret
      say(`Sauvegarde envoyée : ${r.pushed} (${fmtBytes(r.bytes)})`);
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  const restoreWebdav = async () => {
    if (!window.confirm("Restaurer la sauvegarde depuis WebDAV ? Les données actuelles seront remplacées.")) return;
    setBusy("dav-restore");
    try {
      const r = await api.restoreWebdav({ url: davFile.trim(), user: davUser.trim() || undefined, password: davPass || undefined }); // ggignore - form field, not a secret
      say(`Sauvegarde restaurée depuis WebDAV (${r.files} fichiers)`);
      setTimeout(() => window.location.reload(), 800);
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(""); }
  };

  const sections: SettingsSection[] = [
    {
      icon: "download",
      title: t("Sauvegarde"),
      rows: [
        show("Télécharger la sauvegarde", "ZIP : réglages, favoris, épingles, playlists, historique et partages") && (
          <SetRow key="dl" label="Télécharger la sauvegarde (ZIP)" desc="Réglages + données utilisateur. La bibliothèque n'est pas incluse : elle est reconstruite par un scan.">
            <button className="btn ghost sm" disabled={busy === "backup"} onClick={downloadBackup}>
              <Icon name="download" size={16} /> {busy === "backup" ? "…" : "Télécharger (.zip)"}
            </button>
          </SetRow>
        ),
        show("Restaurer une sauvegarde", "Depuis un fichier ZIP précédemment téléchargé") && (
          <SetRow key="restore" label="Restaurer une sauvegarde" desc="Remplace réglages, favoris, épingles, playlists, historique et partages — l'interface se recharge ensuite">
            <input ref={fileRef} type="file" accept=".zip,application/zip" style={{ display: "none" }}
              onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ""; if (f) void restoreFile(f); }} />
            <button className="btn ghost sm" disabled={busy === "restore"} onClick={() => fileRef.current?.click()}>
              <Icon name="eject" size={16} /> {busy === "restore" ? "…" : "Choisir un .zip…"}
            </button>
          </SetRow>
        ),
        show("WebDAV", "Envoyer ou restaurer la sauvegarde sur un serveur WebDAV (Nextcloud, NAS…)") && (
          <SetRow key="webdav" label="Sauvegarde WebDAV" desc="Envoi : URL du dossier. Restauration : URL complète du fichier .zip. Identifiants facultatifs.">
            <div style={{ display: "flex", flexDirection: "column", gap: 6, alignItems: "flex-end" }}>
              <input type="text" value={davBase} placeholder="https://nas/dav/auris/ (envoi)" style={{ width: 330 }}
                onChange={(e) => setDavBase(e.target.value)} />
              <input type="text" value={davFile} placeholder="https://nas/dav/auris/backup.zip (restauration)" style={{ width: 330 }}
                onChange={(e) => setDavFile(e.target.value)} />
              <div style={{ display: "flex", gap: 6 }}>
                <input type="text" value={davUser} placeholder="utilisateur" style={{ width: 120 }} onChange={(e) => setDavUser(e.target.value)} />
                <input type="password" value={davPass} placeholder="mot de passe" style={{ width: 140 }} onChange={(e) => setDavPass(e.target.value)} />
              </div>
              <div style={{ display: "flex", gap: 6 }}>
                <button className="btn ghost sm" disabled={busy === "dav-push" || !davBase.trim()} onClick={pushWebdav}>
                  <Icon name="server" size={16} /> {busy === "dav-push" ? "…" : "Envoyer"}
                </button>
                <button className="btn ghost sm" disabled={busy === "dav-restore" || !davFile.trim()} onClick={restoreWebdav}>
                  {busy === "dav-restore" ? "…" : "Restaurer"}
                </button>
              </div>
            </div>
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "star",
      title: t("Last.fm / MusicBrainz"),
      rows: [
        show("Last.fm", "Scrobble automatique et « en cours de lecture » vers Last.fm") && (
          <SetRow key="lf-on" label="Last.fm" desc="Scrobble quand la piste dépasse 50 % de sa durée (ou 4 min, min 30 s) + « en cours de lecture »">
            <Switch checked={lf.enabled} label="Last.fm" onChange={(v) => setLastfm("enabled", v)} />
          </SetRow>
        ),
        show("Clés API Last.fm", "api_key + shared_secret du compte API Last.fm") && (
          <SetRow key="lf-key" label="Clés API Last.fm" desc="Créer un compte API sur last.fm/api/account/create (32 caractères hex)">
            <div style={{ display: "flex", flexDirection: "column", gap: 6, alignItems: "flex-end" }}>
              <SecretInput value={lf.api_key} placeholder="api_key (32 hex)" ariaLabel="api_key" style={{ width: 310 }} trim
                onSave={(v) => setLastfm("api_key", v)} />
              <SecretInput value={lf.shared_secret} placeholder="shared_secret" ariaLabel="shared_secret" style={{ width: 310 }}
                onSave={(v) => setLastfm("shared_secret", v)} />
            </div>
          </SetRow>
        ),
        show("Session Last.fm", "Autorisation du compte (flux token → navigateur → session)") && (
          <SetRow key="lf-auth" label="Session Last.fm" desc={lf.session_key ? "Session enregistrée" : "Aucune session enregistrée"}>
            <div style={{ display: "flex", gap: 6, flexWrap: "wrap", justifyContent: "flex-end" }}>
              <button className="btn ghost sm" disabled={!lf.api_key || !lf.shared_secret} onClick={async () => {
                try {
                  const r = await api.lastfmToken();
                  lfToken.current = r.token;
                  window.open(r.auth_url, "_blank", "noopener");
                  say("Autorisez Auris sur Last.fm dans l'onglet ouvert, puis cliquez sur « Finaliser »");
                } catch (e) { say(e instanceof Error ? e.message : String(e)); }
              }}>1. Autoriser…</button>
              <button className="btn ghost sm" disabled={!lfToken.current} onClick={async () => {
                try {
                  const r = await api.lastfmSession(lfToken.current!);
                  lfToken.current = null;
                  await setLastfm("session_key", r.session_key);
                  say(`Session enregistrée pour ${r.name}`);
                } catch (e) { say(e instanceof Error ? e.message : String(e)); }
              }}>2. Finaliser la session</button>
              <button className="btn ghost sm" disabled={!lf.session_key} onClick={async () => {
                try {
                  const r = await api.lastfmTest();
                  say(`Last.fm connecté : ${r.name ?? "?"} (${r.playcount ?? 0} écoutes)`);
                } catch (e) { say(e instanceof Error ? e.message : String(e)); }
              }}>Tester</button>
            </div>
          </SetRow>
        ),
        show("MusicBrainz", "Fiche recording (sortie, label, tags, ISRC, note) dans l'onglet Infos") && (
          <SetRow key="mb" label="MusicBrainz" desc="API publique WS2 (1 req/s, cache 10 min) — enrichit l'onglet Infos de la lecture en cours">
            <Switch checked={mb.enabled} label="MusicBrainz" onChange={(v) => setMb("enabled", v)} />
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "wave",
      title: t("ListenBrainz"),
      rows: [
        show("ListenBrainz", "Scrobble automatique vers ListenBrainz (serveur public ou auto-hébergé)") && (
          <SetRow key="lb-on" label="ListenBrainz" desc="Chaque morceau écouté au-delà du seuil (50 % ou 4 min) est envoyé à ListenBrainz (#108)">
            <Switch checked={lb.enabled} label="ListenBrainz" onChange={(v) => setLb("enabled", v)} />
          </SetRow>
        ),
        show("Token ListenBrainz", "User token du compte (listenbrainz.org/settings ou instance perso)") && (
          <SetRow key="lb-token" label="Token ListenBrainz" desc="User token du compte — visible sur la page des réglages de votre instance ListenBrainz">
            <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
              <SecretInput value={lb.user_token} placeholder="user token" style={{ width: 260 }} trim
                onSave={(v) => setLb("user_token", v)} />
              <button className="btn ghost sm" disabled={!lb.user_token} onClick={async () => {
                try {
                  const r = await api.listenbrainzTest();
                  say(`ListenBrainz connecté : ${r.user ?? "?"}`);
                } catch (e) { say(e instanceof Error ? e.message : String(e)); }
              }}>Tester</button>
            </div>
          </SetRow>
        ),
        show("URL ListenBrainz", "Instance auto-hébergée (défaut : api.listenbrainz.org)") && (
          <SetRow key="lb-url" label="URL ListenBrainz" desc="Laisser vide pour le serveur public ; ex. https://lb.mondomaine.tld pour une instance perso">
            <input type="text" value={lb.base_url ?? ""} placeholder="https://api.listenbrainz.org" style={{ width: 260 }}
              onChange={(e) => setLb("base_url", e.target.value.trim() || null)} />
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "share",
      title: t("Discord"),
      rows: [
        show("Discord Rich Presence", "Affiche la lecture en cours sur votre profil Discord") && (
          <SetRow key="dc-on" label="Rich Presence" desc="La piste en cours apparaît sur votre profil Discord (« écoute Auris ») — via l'IPC local, aucune donnée ne transite par nos serveurs (#115)">
            <Switch checked={dc.enabled} label="Rich Presence" onChange={(v) => setDiscord("enabled", v)} />
          </SetRow>
        ),
        show("Application Discord", "Client ID de l'application Discord (discord.com/developers/applications)") && (
          <SetRow key="dc-id" label="Application Discord" desc="Créez une app sur discord.com/developers/applications et collez son Application ID (18-20 chiffres)">
            <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
              <input type="text" value={dc.client_id} placeholder="client_id (18-20 chiffres)" style={{ width: 260 }}
                onChange={(e) => setDiscord("client_id", e.target.value.trim())} />
              <button className="btn ghost sm" disabled={!dc.client_id} onClick={async () => {
                try {
                  const r = await api.discordTest();
                  say(r.detail ?? "Discord détecté");
                } catch (e) { say(e instanceof Error ? e.message : String(e)); }
              }}>Tester</button>
            </div>
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "wifi",
      title: t("Réseau"),
      rows: [
        show("Nom d'hôte", "Nom d'hôte souhaité pour la machine (Linux uniquement)") && (
          <SetRow key="hostname" label="Nom d'hôte" desc="Appliqué au mieux selon l'OS (Linux uniquement)">
            <input type="text" value={nw.hostname ?? ""} placeholder="auris.local" style={{ width: 220 }}
              onChange={(e) => setNetwork("hostname", e.target.value.trim() || null)} />
          </SetRow>
        ),
        show("Enceinte DLNA", "MediaRenderer UPnP AVTransport BubbleUPnP Hi-Fi Cast diffuser") && (
          <SetRow key="dlna" label="Enceinte DLNA" desc="Auris apparaît comme enceinte DLNA (AVTransport + volume) dans BubbleUPnP, Hi-Fi Cast… pour recevoir de la musique poussée depuis un autre appareil">
            <Switch checked={nw.dlna_renderer} label="DLNA" onChange={(v) => setNetwork("dlna_renderer", v)} />
          </SetRow>
        ),
        show("Interfaces réseau", "État Ethernet/Wi-Fi, route par défaut, activer/désactiver") && (
          <SetRow key="netif" label="Interfaces réseau" desc="État des interfaces (Ethernet + Wi-Fi peuvent être actives en même temps) — activer/désactiver exige les droits root/administrateur">
            <NetInterfaces say={say} />
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "folder",
      title: t("Sources"),
      rows: [
        show("Découverte de métadonnées musicales", "Tags et pochettes extraits à l'indexation") && (
          <SetRow key="metadata" label="Découverte de métadonnées musicales" desc="Extraction des tags et pochettes lors du scan">
            <Switch checked={so.metadata_discovery} label="métadonnées" onChange={(v) => setSources("metadata_discovery", v)} />
          </SetRow>
        ),
        <SetRow key="health" label={t("Vérification périodique des sources")} desc={t("Sonde de santé toutes les 30 min (latence + lecture d'un extrait), pastille dans la page Sources")}>
          <Switch checked={so.health_check} label={t("Vérification périodique des sources")} onChange={(v) => setSources("health_check", v)} />
        </SetRow>,
        <SetRow key="stream-order" label={t("Ordre de recherche des flux")} desc={t("Pour un titre distant (lien Spotify), les sources sont essayées dans cet ordre ; Deezer et SoundCloud (extraits de 30 s) sont ignorés")}>
          <StreamOrderList order={so.stream_order} onChange={(o) => setSources("stream_order", o)} />
        </SetRow>,
      ].filter(Boolean) as React.ReactNode[],
    },
    {
      icon: "share",
      title: t("Partage"),
      rows: [
        show("Liens de partage", "URL publiques /share/<token> pour écouter une piste, un album ou une playlist depuis un autre appareil") && (
          <SetRow key="shares" label="Liens de partage" desc={shares.length ? `${shares.length} lien(s) actif(s)` : "aucun lien actif"}>
            <button className="btn ghost sm" onClick={loadShares}><Icon name="refresh" size={16} /> Actualiser</button>
          </SetRow>
        ),
        show("API Subsonic", "Serveur compatible Subsonic (lecture seule) pour clients tiers : DSub, Ultrasonic, Strawberry…") && (
          <SetRow key="subsonic" label="API Subsonic" desc="Serveur compatible Subsonic (lecture seule) pour clients tiers : DSub, Ultrasonic, Strawberry…">
            <code>{window.location.origin}/rest</code>
          </SetRow>
        ),
        show("Serveur MPD", "Protocole MPD sur port 6600 pour clients tiers : Cantata, Mpdroid, MALP, mconnectHD…") && (
          <SetRow key="mpd" label="Serveur MPD" desc="Protocole MPD (Music Player Daemon) pour clients tiers : Cantata, Mpdroid, MALP, mconnectHD…">
            <code>{window.location.hostname}:6600</code>
          </SetRow>
        ),
      ].filter(Boolean) as React.ReactNode[],
    },
  ];

  return { sections, shares, loadShares };
}

export function ActiveSharesCard({
  shares,
  loadShares,
  say,
}: {
  shares: ShareLink[];
  loadShares: () => void;
  say: (m: string) => void;
}) {
  return (
    <section className="set-card">
      <h2>Liens de partage actifs</h2>
      {shares.length === 0 && <div className="empty">Aucun lien — partagez une piste (barre de lecture), un album ou une playlist.</div>}
      {shares.map((sh) => (
        <div key={sh.token} className="share-row">
          <span className="badge">{sh.kind}</span>
          <span className="share-title">{sh.title}</span>
          <code className="share-url">{api.shareUrl(sh.token)}</code>
          <button className="icon-btn" title="Copier le lien" onClick={async () => { await navigator.clipboard?.writeText(api.shareUrl(sh.token)).catch(() => { }); say("Lien copié dans le presse-papiers"); }}><Icon name="copy" size={16} /></button>
          <button className="icon-btn" title="Ouvrir dans un onglet" onClick={() => window.open(api.shareUrl(sh.token), "_blank")}><Icon name="link" size={16} /></button>
          <button className="icon-btn danger" title="Révoquer ce lien" onClick={async () => { try { await api.deleteShare(sh.token); say("Lien révoqué"); loadShares(); } catch (e) { say(e instanceof Error ? e.message : String(e)); } }}><Icon name="trash" size={16} /></button>
        </div>
      ))}
    </section>
  );
}
