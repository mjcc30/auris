import { Icon } from "../Icon";
import { api, makeSource, type InputDevice, type MountInfo, type Source } from "../api";
import { FsPicker } from "./FsPicker";
import { t } from "../i18n";
import { keepEditedFields, showYoutubeTab, type SourceKindTab } from "../sources";
import { slugify } from "../text";
import type { Say } from "./Toast";
import { useEffect, useRef, useState } from "react";

/** #538/#540 — libellé du résultat d'un test de lecture (piste + format lisible). */
export function formatTestResult(r: { track: string | null; format: unknown }): string {
  const f = r.format as { kind?: string; sample_rate?: number; bits?: number } | null;
  const fmt = f && f.kind === "pcm" && f.sample_rate ? `${f.bits ?? 16} bits / ${f.sample_rate / 1000} kHz` : "";
  return r.track
    ? t("Lecture OK — « {track} » ({format})", { track: r.track, format: fmt })
    : t("Lecture OK ({format})", { format: fmt });
}

export function SourceModal({ source, sources, onClose, refresh, say, onProbe }: { source: Source | null; sources: Source[]; onClose: () => void; refresh: () => Promise<void>; say: Say; onProbe: (id: string) => void }) {
  const editing = source;
  const [tab, setTab] = useState<SourceKindTab>(editing ? (editing.kind as SourceKindTab) : "local");
  const [name, setName] = useState(editing?.name ?? "");
  const [path, setPath] = useState(String((editing as Record<string, unknown> | null)?.path ?? ""));
  const [host, setHost] = useState(String((editing as Record<string, unknown> | null)?.host ?? ""));
  const [share, setShare] = useState(String((editing as Record<string, unknown> | null)?.share ?? ""));
  const [user, setUser] = useState(String((editing as Record<string, unknown> | null)?.user ?? ""));
  const [password, setPassword] = useState(String((editing as Record<string, unknown> | null)?.password ?? "")); // #739 masked by the server
  const [basePath, setBasePath] = useState(String((editing as Record<string, unknown> | null)?.base_path ?? ""));
  const [url, setUrl] = useState(String((editing as Record<string, unknown> | null)?.url ?? (editing as Record<string, unknown> | null)?.base_url ?? ""));
  const [quality, setQuality] = useState(String((editing as Record<string, unknown> | null)?.quality ?? "hires"));
  // #316 — qualité yt-dlp de la source YouTube ("auto" = bestaudio, ou un itag)
  const [ytQuality, setYtQuality] = useState(String((editing as Record<string, unknown> | null)?.quality ?? "auto"));
  // #316 — search YouTube Music (audio tracks) instead of web search (mixes in Music Videos)
  const [ytMusicOnly, setYtMusicOnly] = useState((editing as Record<string, unknown> | null)?.music_only !== false);
  const [clientId, setClientId] = useState(String((editing as Record<string, unknown> | null)?.client_id ?? ""));
  const [qobuzToken, setQobuzToken] = useState(""); // #538 — token de session collé dès l'ajout
  const [qobuzAppId, setQobuzAppId] = useState(String((editing as Record<string, unknown> | null)?.app_id ?? ""));
  const [tidalToken, setTidalToken] = useState(""); // #540 — access_token collé dès l'ajout
  const [tidalRefresh, setTidalRefresh] = useState(""); // #540 — refresh_token (optionnel)
  // #737 — Spotify Connect (librespot)
  const [spotifyDeviceName, setSpotifyDeviceName] = useState(String((editing as Record<string, unknown> | null)?.device_name ?? ""));
  const [spotifyUsername, setSpotifyUsername] = useState(String((editing as Record<string, unknown> | null)?.username ?? ""));
  const [spotifyPassword, setSpotifyPassword] = useState(String((editing as Record<string, unknown> | null)?.password ?? "")); // #739 masked by the server
  const [spotifyCredentialsPath, setSpotifyCredentialsPath] = useState(String((editing as Record<string, unknown> | null)?.credentials_path ?? ""));
  const [spotifyBitrate, setSpotifyBitrate] = useState(Number((editing as Record<string, unknown> | null)?.bitrate ?? 320));
  const [spotifyBackend, setSpotifyBackend] = useState(String((editing as Record<string, unknown> | null)?.backend ?? ""));
  const [spotifyAlsaDevice, setSpotifyAlsaDevice] = useState(String((editing as Record<string, unknown> | null)?.alsa_device ?? "default"));
  const [spotifyCacheDir, setSpotifyCacheDir] = useState(String((editing as Record<string, unknown> | null)?.cache_dir ?? ""));
  const [mounts, setMounts] = useState<MountInfo[]>([]);
  const [detecting, setDetecting] = useState(false);
  const [inDevice, setInDevice] = useState(String((editing as Record<string, unknown> | null)?.device ?? ""));
  const [inDevices, setInDevices] = useState<InputDevice[]>([]);
  const [ytdlpInstalled, setYtdlpInstalled] = useState(false); // #875 — YouTube tab needs yt-dlp
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [fsOpen, setFsOpen] = useState(false); // explorateur de dossiers hôte (#151)
  const segRef = useRef<HTMLDivElement>(null);

  const uniqueId = (base: string) => {
    let id = base;
    let n = 2;
    while (sources.some((s) => s.id === id && s.id !== editing?.id)) { id = `${base}-${n}`; n += 1; }
    return id;
  };

  const build = (): Source | null => {
    if (!name.trim()) return null;
    const id = editing?.id ?? uniqueId(tab === "usb" ? `usb-${slugify(name)}` : slugify(name));
    switch (tab) {
      case "local": return path.trim() ? makeSource(id, name.trim(), "local", { path: path.trim() }) : null;
      case "usb": return path.trim() ? makeSource(id, name.trim(), "usb", { path: path.trim() }) : null;
      case "smb": return host.trim() && share.trim() ? makeSource(id, name.trim(), "smb", { host: host.trim(), share: share.trim(), user: user.trim(), password, base_path: basePath.trim() }) : null;
      case "radio": return url.trim() ? makeSource(id, name.trim(), "radio", { url: url.trim() }) : null;
      case "http": return makeSource(id, name.trim(), "http", { base_url: url.trim() || null });
      case "upnp": return url.trim() ? makeSource(id, name.trim(), "upnp", { url: url.trim() }) : null;
      case "qobuz": return makeSource(id, name.trim(), "qobuz", { user: user.trim(), password, quality, app_id: qobuzAppId.trim() || null }); // #538 app_id optionnel ; token collé ensuite via « Connecter » (#289)
      case "tidal": return makeSource(id, name.trim(), "tidal", { quality, client_id: clientId.trim() || null }); // #516
      case "linein": return makeSource(id, name.trim(), "linein", { device: inDevice || null });
      case "archive": return makeSource(id, name.trim(), "archive", {});
      case "deezer": return makeSource(id, name.trim(), "deezer", {});
      case "spotifyprobe": return makeSource(id, name.trim(), "spotifyprobe", {});
      case "jamendo": return makeSource(id, name.trim(), "jamendo", { client_id: clientId.trim() || null });
      case "youtube": return makeSource(id, name.trim(), "youtube", { quality: ytQuality, music_only: ytMusicOnly }); // #316
      case "spotify": return makeSource(id, name.trim(), "spotify", { // #737
        device_name: spotifyDeviceName.trim(),
        username: spotifyUsername.trim(),
        password: spotifyPassword,
        credentials_path: spotifyCredentialsPath.trim(),
        bitrate: spotifyBitrate,
        backend: spotifyBackend.trim(),
        alsa_device: spotifyAlsaDevice.trim(),
        cache_dir: spotifyCacheDir.trim(),
      });
    }
  };

  const submit = async () => {
    const src = build();
    if (!src) { setError("Champs obligatoires manquants"); say("Champs obligatoires manquants", "error"); return; }
    setBusy(true);
    setError(null);
    try {
      if (editing) await api.updateSource(editing.id, { ...keepEditedFields(editing, tab), ...src } as Source);
      else await api.addSource(src);
      say(editing ? `Source « ${src.name} » modifiée` : `Source « ${src.name} » ajoutée`);
      onProbe(src.id); // sonde immédiate après ajout OU édition : l'ancienne sonde (badge HS) ne doit pas survivre (#314)
      if (tab === "qobuz" && qobuzToken.trim()) {
        // #538 — token collé dès l'ajout : on le valide auprès de Qobuz, puis on teste la lecture
        const r = await api.oauthToken(src.id, { userAuthToken: qobuzToken.trim(), ...(qobuzAppId.trim() ? { appId: qobuzAppId.trim() } : {}) });
        say(r.user ? `${t("Token enregistré — compte Qobuz connecté")} (${r.user})` : t("Token enregistré — compte Qobuz connecté"));
        say(formatTestResult(await api.testSourcePlayback(src.id)));
      }
      if (tab === "tidal" && tidalToken.trim()) {
        // #540 — token collé dès l'ajout (flux OAuth bloquant) : validé auprès de Tidal, puis test de lecture
        const r = await api.oauthToken(src.id, { accessToken: tidalToken.trim(), ...(tidalRefresh.trim() ? { refreshToken: tidalRefresh.trim() } : {}) });
        say(r.user ? `${t("Token enregistré — compte Tidal connecté")} (${r.user})` : t("Token enregistré — compte Tidal connecté"));
        say(formatTestResult(await api.testSourcePlayback(src.id)));
      }
      onClose();
      await refresh();
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setError(msg); // visible dans la modale, pas seulement en toast (#146)
      say(msg, "error");
    }
    finally { setBusy(false); }
  };

  const detect = async () => {
    setDetecting(true);
    try { setMounts(await api.usbDevices()); }
    catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setDetecting(false); }
  };

  const kinds: [SourceKindTab, string][] = [["local", "Dossier local"], ["usb", "USB"], ["smb", "NAS (SMB/CIFS)"], ["radio", "Radio"], ["http", "URL HTTP"], ["upnp", "UPnP/DLNA"], ["qobuz", "Qobuz"], ["tidal", "Tidal"], ["linein", "Line-in"], ["archive", "Internet Archive"], ["deezer", "Deezer (30 s)"], ["spotifyprobe", "Spotify (30 s)"], ["jamendo", "Jamendo (CC)"], ["youtube", "YouTube (yt-dlp)"], ["spotify", "Spotify Connect"]];

  useEffect(() => {
    api.ytdlpStatus().then((st) => setYtdlpInstalled(st.installed)).catch(() => {});
  }, []);

  useEffect(() => {
    if (tab === "linein") api.inputDevices().then(setInDevices).catch(() => {});
  }, [tab]);

  // Onglet actif toujours visible dans la rangée scrollable (#146).
  useEffect(() => {
    segRef.current?.querySelector(".seg-btn.active")?.scrollIntoView({ block: "nearest", inline: "center" });
  }, [tab]);

  return (
    <>
    <div className="modal-bg" onClick={onClose}>
      <div className="modal wide" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>{editing ? `Modifier « ${editing.name} »` : "Ajouter une source"}</h2>
          <button className="icon-btn" onClick={onClose}><Icon name="close" size={20} /></button>
        </div>

        <div className="seg" ref={segRef}>
          {kinds.filter(([k]) => k !== "youtube" || showYoutubeTab(ytdlpInstalled, editing?.kind ?? null)).map(([k, label]) => (
            <button key={k} className={`seg-btn ${tab === k ? "active" : ""}`} disabled={!!editing && editing.kind !== k} onClick={() => setTab(k)}>{label}</button>
          ))}
        </div>

        <div className="form-grid">
          <label>Nom / alias<input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder={tab === "smb" ? "musique" : "Ma musique"} /></label>
          {(tab === "local" || tab === "usb") && (
            <div className="span2 path-row">
              <label>Chemin du dossier<input type="text" value={path} onChange={(e) => setPath(e.target.value)} placeholder="C:\Musique · /mnt/nas/musique · E:\" /></label>
              <button type="button" className="btn ghost sm" onClick={() => setFsOpen(true)}><Icon name="folder" size={16} /> {t("Parcourir…")}</button>
            </div>
          )}
          {tab === "usb" && (
            <div className="span2">
              <button className="btn ghost sm" disabled={detecting} onClick={detect}><Icon name="usb" size={16} /> {detecting ? "Détection…" : "Détecter les disques USB"}</button>
              {mounts.length > 0 && (
                <div className="mounts">
                  {mounts.map((m) => (
                    <button key={m.path} className="mount-row" onClick={() => { setPath(m.path); setName((n) => n || m.label); }}>
                      <Icon name="usb" size={18} /> {m.label} <span className="meta">{m.path}</span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}
          {tab === "smb" && (
            <>
              <label>Adresse IP du NAS<input type="text" value={host} onChange={(e) => setHost(e.target.value)} placeholder="192.168.1.10" /></label>
              <label>Type de partage
                <select value="CIFS" disabled><option>CIFS (SMB)</option></select>
              </label>
              <label>Chemin (partage)<input type="text" value={share} onChange={(e) => setShare(e.target.value)} placeholder="music" /></label>
              <label>Nom d'utilisateur (facultatif)<input type="text" value={user} onChange={(e) => setUser(e.target.value)} placeholder="laisser vide = accès invité (guest)" /></label>
              <label>Mot de passe (facultatif)<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} placeholder="••••••" /></label>
              <details className="span2 adv">
                <summary><Icon name="chevron" size={16} /> Options avancées</summary>
                <label>Sous-dossier racine (facultatif)<input type="text" value={basePath} onChange={(e) => setBasePath(e.target.value)} placeholder="flac" /></label>
              </details>
            </>
          )}
          {(tab === "radio" || tab === "http") && (
            <label className="span2">URL{tab === "http" ? " (m3u/m3u8 ou fichier direct, facultatif)" : " du flux"}<input type="text" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://…" /></label>
          )}
          {tab === "archive" && (
            <div className="span2 meta">Catalogue audio gratuit d'archive.org (Internet Archive) — recherche, albums et lecture complète, sans compte ni clé.</div>
          )}
          {tab === "deezer" && (
            <div className="span2 meta">Extraits 30 s via l'API publique Deezer — recherche et top du chart jouables directement, sans compte ni clé.</div>
          )}
          {tab === "spotifyprobe" && (
            <div className="span2 meta">Extraits 30 s via les pages publiques open.spotify.com — collez un lien Spotify (piste, album, playlist ou artiste) dans la Recherche, puis cliquez « Écouter les extraits 30 s » dans les résultats pour l'ouvrir dans Parcourir et écouter les extraits, sans compte. Limite : 10 titres par artiste. Pas de recherche ni de lecture complète.</div>
          )}
          {tab === "jamendo" && (
            <>
              <div className="span2 meta">Musique Creative Commons (Jamendo) — lecture complète, sans compte. Inscrivez-vous gratuitement sur developer.jamendo.com pour obtenir un client_id.</div>
              <label className="span2">client_id Jamendo<input type="text" value={clientId} onChange={(e) => setClientId(e.target.value)} placeholder="votre client_id (developer.jamendo.com)" /></label>
            </>
          )}
          {tab === "youtube" && (
            <>
              <label className="span2 chk"><input type="checkbox" checked={ytMusicOnly} onChange={(e) => setYtMusicOnly(e.target.checked)} /> Rechercher sur YouTube Music (pistes audio, sans les « Music Video »)</label>
              <label className="span2">Qualité audio (format yt-dlp)
                <select value={ytQuality} onChange={(e) => setYtQuality(e.target.value)}>
                  <option value="auto">Automatique (meilleur audio)</option>
                  <option value="251">Opus 160 kbps (itag 251)</option>
                  <option value="140">AAC 128 kbps — m4a (itag 140)</option>
                  <option value="250">Opus 70 kbps (itag 250)</option>
                  <option value="249">Opus 50 kbps (itag 249)</option>
                </select>
              </label>
            </>
          )}
          {tab === "upnp" && (
            <label className="span2">URL de description du serveur UPnP/DLNA (ex. http://192.168.1.10:8200/desc.xml) — utile si la découverte SSDP est bloquée<input type="text" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="http://…/desc.xml" /></label>
          )}
          {tab === "linein" && (
            <>
              <label className="span2">Périphérique d'entrée (line-in, optique, HDMI eARC, boucle « ce que tu entends »…)
                <select value={inDevice} onChange={(e) => setInDevice(e.target.value)}>
                  <option value="">Entrée par défaut{` ★`}</option>
                  {inDevices.map((d) => <option key={d.name} value={d.name}>{d.name}{d.is_default ? " ★" : ""}</option>)}
                </select>
              </label>
              <div className="span2 meta">La source joue l'entrée en direct (badge « EN DIRECT »), en passthrough vers la sortie choisie. Sous Windows, utilisez une boucle (ex. « Stereo Mix » / VB-Cable) pour capturer la sortie du PC.</div>
            </>
          )}
          {tab === "qobuz" && (
            <>
              <label>Identifiant Qobuz (e-mail)<input type="text" value={user} onChange={(e) => setUser(e.target.value)} placeholder="prenom@exemple.com" /></label>
              <label>Mot de passe<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} placeholder="••••••" autoComplete="new-password" /></label>
              <label>Qualité de lecture
                <select value={quality} onChange={(e) => setQuality(e.target.value)}>
                  <option value="hires">Hi-Res (jusqu'à 24 bits / 192 kHz)</option>
                  <option value="flac">FLAC 16 bits / 44,1 kHz</option>
                  <option value="mp3">MP3 320 kbps</option>
                </select>
              </label>
              <label className="span2">{t("Token de session (optionnel — connexion et test de lecture à l'ajout)")}
                <input type="password" value={qobuzToken} onChange={(e) => setQobuzToken(e.target.value)} placeholder="X-User-Auth-Token (play.qobuz.com)" autoComplete="off" />
              </label>
              <label className="span2">{t("App ID (optionnel — celui du lecteur web par défaut)")}<input type="text" value={qobuzAppId} onChange={(e) => setQobuzAppId(e.target.value)} autoComplete="off" /></label>
              <div className="span2 meta">La lecture passe par l'API Qobuz avec votre compte ; les pistes sont résolues en URL signée à la lecture. La navigation (favoris, playlists, recherche) est disponible dans « Parcourir ». Sans mot de passe (compte Google) : laissez les identifiants vides et utilisez le bouton « Connecter » de la liste avec un token de session (#289). Si vous collez le token ici, il est validé à l'ajout et un test de lecture est lancé (#538).</div>
            </>
          )}
          {tab === "tidal" && (
            <>
              <label>Qualité de lecture
                <select value={quality} onChange={(e) => setQuality(e.target.value)}>
                  <option value="low">Basse (AAC 64 kbps)</option>
                  <option value="high">Haute (AAC 320 kbps)</option>
                  <option value="lossless">Lossless (FLAC 16 bits / 44,1 kHz)</option>
                  <option value="hires">Hi-Res lossless (FLAC 24 bits, MQA)</option>
                  <option value="auto">La plus haute possible (Dolby Atmos inclus si dispo)</option>
                </select>
              </label>
              <label className="span2">client_id Tidal<input type="text" value={clientId} onChange={(e) => setClientId(e.target.value)} placeholder="votre client_id (developer.tidal.com)" /></label>
              <label className="span2">{t("Access token Bearer (optionnel — connexion et test de lecture à l'ajout, #540)")}
                <input type="password" value={tidalToken} onChange={(e) => setTidalToken(e.target.value)} placeholder="Authorization: Bearer … (tidal.com)" autoComplete="off" />
              </label>
              <label className="span2">{t("Refresh token (optionnel — renouvellement auto)")}
                <input type="password" value={tidalRefresh} onChange={(e) => setTidalRefresh(e.target.value)} autoComplete="off" />
              </label>
              <div className="span2 meta">Créez une app gratuite sur developer.tidal.com et enregistrez-y la redirect_uri loopback « http://127.0.0.1:9095/callback » (sinon Tidal renvoie l'erreur 1005), puis collez ici son client_id. Connexion ensuite par redirection OAuth (comme Volumio) : cliquez sur « Connecter » sur la carte de la source et validez dans l'onglet du navigateur ouvert. Si la redirection bloque (popup, erreur 1005, port injoignable), collez plutôt l'access token Bearer ici ou via le bouton clé de la carte (#540) : il est validé à l'ajout et un test de lecture est lancé. La lecture passe par l'API Tidal avec votre compte ; favoris, playlists et recherche dans « Parcourir ».</div>
            </>
          )}
          {tab === "spotify" && (
            <>
              <div className="span2 meta">Spotify Connect via <code>librespot</code> — Auris apparaît comme une enceinte dans l'app Spotify. Comme `linein`, c'est une entrée qui reçoit l'audio, pas un catalogue à parcourir. Le binaire <code>librespot</code> doit être installé (env <code>AURIS_LIBRESPOT_BIN</code> ou PATH).</div>
              <label>Nom de l'enceinte (vide = nom de l'appareil)<input type="text" value={spotifyDeviceName} onChange={(e) => setSpotifyDeviceName(e.target.value)} placeholder="Salon" /></label>
              <label>Débit
                <select value={spotifyBitrate} onChange={(e) => setSpotifyBitrate(Number(e.target.value))}>
                  <option value={96}>96 kbps</option>
                  <option value={160}>160 kbps</option>
                  <option value={320}>320 kbps</option>
                </select>
              </label>
              <label>Nom d'utilisateur Spotify<input type="text" value={spotifyUsername} onChange={(e) => setSpotifyUsername(e.target.value)} placeholder="nom d'utilisateur (auth legacy)" autoComplete="off" /></label>
              <label>Mot de passe Spotify<input type="password" value={spotifyPassword} onChange={(e) => setSpotifyPassword(e.target.value)} placeholder="•••••• (ou vide si credentials.json)" autoComplete="new-password" /></label>
              <label className="span2">Chemin credentials.json (recommandé, OAuth)<input type="text" value={spotifyCredentialsPath} onChange={(e) => setSpotifyCredentialsPath(e.target.value)} placeholder="/chemin/vers/credentials.json" /></label>
              <label>Backend librespot (vide = auto)<input type="text" value={spotifyBackend} onChange={(e) => setSpotifyBackend(e.target.value)} placeholder="alsa / rodio" /></label>
              <label>Périphérique ALSA<input type="text" value={spotifyAlsaDevice} onChange={(e) => setSpotifyAlsaDevice(e.target.value)} placeholder="default" /></label>
              <label className="span2">Dossier de cache librespot (vide = <code>&lt;data-dir&gt;/spotify-cache</code>)<input type="text" value={spotifyCacheDir} onChange={(e) => setSpotifyCacheDir(e.target.value)} placeholder="laisser vide pour le défaut" /></label>
            </>
          )}
        </div>

        {error && <div className="form-error" role="alert">{error}</div>}
        <div className="modal-foot">
          <button className="btn ghost" onClick={onClose} disabled={busy}>Annuler</button>
          <button className="btn" disabled={busy || !build()} onClick={submit}>
            {busy
              ? <><Icon name="refresh" size={14} className="spin" /> {editing ? t("Enregistrement…") : t("Ajout en cours…")}</>
              : editing ? "Enregistrer les modifications" : "Ajouter la source"}
          </button>
        </div>
      </div>
    </div>
    {fsOpen && <FsPicker initial={path} onPick={(p) => { setPath(p); setFsOpen(false); }} onClose={() => setFsOpen(false)} say={say} />}
    </>
  );
}

// ---------- Réglages (menu façon Volumio Nova) ----------

