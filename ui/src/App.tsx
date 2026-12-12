import { isCoverBackground } from "./appearance";
import { Icon } from "./Icon";
import { api, dopCarrier, type AlarmsInfo, type AppearanceSettings, type AudioDevice, type AuthStatus, type DopStatus, type FavKind, type Favorites, type FlowStatus, type LibraryStats, type Packs, type PinKind, type Pins, type PlayerState, type Playlist, type Settings, type Source, type SourceHealth, type SystemInfo, type Track, type UpdateInfo, type UpnpDevice } from "./api";
import { BrowserAudio } from "./browserAudio";
import { isDemo } from "./demo";
import { NowPlayingPanel } from "./components/NowPlayingPanel";
import { PlayerBar } from "./components/PlayerBar";
import { Sidebar } from "./components/Sidebar";
import { dismissedUpdateVersion, UpdateModal } from "./components/UpdateModal";
import { SearchView } from "./views/Search";
import { TabBar } from "./components/TabBar";
import { TrackMenu } from "./components/TrackTable";
import { loadLocalePack, setLocale, t } from "./i18n";
import { liveOverride } from "./player";
import { loadQuickActions, QA_EVENT, type QuickActionId } from "./quickactions";
import { clampedSeek, clampedVolume, isEditableTarget, playerShortcut } from "./shortcuts";
import { autoMixUris, queueRemaining, shouldAutoMix } from "./queue";
import { FLOW_TICK_MS, shouldRefreshFlow } from "./flow";
import { qaToggle } from "./homeqa";
import { onAccentFor, shade } from "./text";
import { textScaleFactor } from "./textscale";
import { themeSettingsVars } from "./themeCatalog";
import { type NpTab, type View } from "./views/types";
import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";

// #177 : vues en chunks séparés (React.lazy) — le premier écran ne charge que
// l'app + la vue active ; les vues probables sont préfetchées pendant la lecture.
const Browse = lazy(() => import("./views/Browse").then((m) => ({ default: m.Browse })));
const Home = lazy(() => import("./views/Home").then((m) => ({ default: m.Home })));
const FavoritesView = lazy(() => import("./views/Library").then((m) => ({ default: m.FavoritesView })));
const Library = lazy(() => import("./views/Library").then((m) => ({ default: m.Library })));
const MultiroomView = lazy(() => import("./views/Multiroom").then((m) => ({ default: m.MultiroomView })));
const Playlists = lazy(() => import("./views/Playlists").then((m) => ({ default: m.Playlists })));
const PluginsView = lazy(() => import("./views/Plugins").then((m) => ({ default: m.PluginsView })));
const Queue = lazy(() => import("./views/Queue").then((m) => ({ default: m.Queue })));
const Radios = lazy(() => import("./views/Radios").then((m) => ({ default: m.Radios })));
const Sources = lazy(() => import("./views/Sources").then((m) => ({ default: m.Sources })));
const DisplayView = lazy(() => import("./views/Display").then((m) => ({ default: m.DisplayView })));
const SignalPathModal = lazy(() => import("./views/Display").then((m) => ({ default: m.SignalPathModal })));
const Downloads = lazy(() => import("./views/Downloads").then((m) => ({ default: m.Downloads })));
const SettingsView = lazy(() => import("./views/Settings").then((m) => ({ default: m.SettingsView })));
const DopBanner = lazy(() => import("./views/Settings").then((m) => ({ default: m.DopBanner })));


/// Événement `beforeinstallprompt` (PWA installable, #95) — absent des lib DOM TS.
interface BeforeInstallPromptEvent extends Event {
  prompt(): Promise<void>;
  userChoice: Promise<{ outcome: "accepted" | "dismissed" }>;
}
/** Onglets du panneau lecture en cours (style Volumio: Pochette / Infos / Paroles). */



function applyAppearance(a: AppearanceSettings) {
  const root = document.documentElement;
  // réglages du pack de thème actif (#155) : --ts-<clé>, et accent du pack prioritaire
  const { vars: tsVars, effectiveAccent } = themeSettingsVars(a.theme_settings ?? {}, a.accent);
  for (const [k, v] of Object.entries(tsVars)) root.style.setProperty(k, v);
  // #178 : taille du texte -> --text-scale sur <html> (consommée par `html { zoom: var(--text-scale) }`)
  root.style.setProperty("--text-scale", String(textScaleFactor(a.text_scale)));
  const theme = a.theme === "system"
    ? (window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark")
    : a.theme;
  let packLink: HTMLLinkElement | null = null;
  if (theme === "dark" || theme === "light") {
    root.dataset.theme = theme;
    document.getElementById("auris-theme-pack")?.remove();
  } else {
    // pack de thème : base sombre, le CSS du pack écrase les variables
    root.dataset.theme = "dark";
    packLink = document.getElementById("auris-theme-pack") as HTMLLinkElement | null;
    if (!packLink) {
      packLink = document.createElement("link");
      packLink.id = "auris-theme-pack";
      packLink.rel = "stylesheet";
      document.head.appendChild(packLink);
    }
    packLink.href = `/api/packs/theme/${encodeURIComponent(a.theme)}.css`;
  }
  root.style.setProperty("--accent", effectiveAccent);
  root.style.setProperty("--accent-dark", shade(effectiveAccent, -20));
  // WCAG AA (#216) : ink des boutons = noir ou blanc selon l'accent (>= 4.5:1)
  root.style.setProperty("--on-accent", onAccentFor(effectiveAccent));
  // Contraste WCAG : en thème clair (pack « color-scheme: light » compris), la couleur
  // d'accent sert aussi de texte (morceau en cours, badges…) — on la fonce pour passer 4.5:1.
  const applyAccentInk = () => {
    const light = theme === "light" || getComputedStyle(root).colorScheme.includes("light");
    root.style.setProperty("--accent-ink", light ? shade(effectiveAccent, -110) : effectiveAccent);
  };
  if (packLink) packLink.onload = applyAccentInk; // re-jugé quand le pack est chargé
  applyAccentInk();
  const metaTc = document.querySelector('meta[name="theme-color"]');
  if (metaTc) metaTc.setAttribute("content", theme === "light" ? "#f5f5f5" : "#121212");
  if (a.background && !isCoverBackground(a.background)) {
    document.body.style.backgroundImage = `linear-gradient(rgba(0,0,0,0.55), rgba(0,0,0,0.8)), url("${a.background}")`;
    document.body.style.backgroundSize = "cover";
    document.body.style.backgroundAttachment = "fixed";
  } else {
    // « Pochette (glow) » (#435) : le fond est rendu par la div .bg-glow floutée
    document.body.style.backgroundImage = "";
    document.body.style.backgroundSize = "";
    document.body.style.backgroundAttachment = "";
  }
}

/** Modale « Options d'alimentation » façon Nova (#436) : redémarrer / éteindre. */
function PowerModal({ onClose, say }: { onClose: () => void; say: (m: string) => void }) {
  const [busy, setBusy] = useState("");
  const run = async (label: "Redémarrer" | "Éteindre", fn: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(label);
    try {
      await fn();
      say(label === "Redémarrer" ? t("Redémarrage demandé") : t("Extinction demandée"));
      onClose();
    } catch (e) {
      say(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy("");
    }
  };
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal" style={{ width: 380 }} onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2><Icon name="power" size={20} /> {t("Options d'alimentation")}</h2>
        </div>
        <p className="dim">{t("Alimentation — redémarrer ou éteindre Auris")}</p>
        <div className="modal-foot">
          <button className="btn ghost" onClick={onClose} disabled={busy !== ""}>{t("Annuler")}</button>
          <button className="btn ghost" disabled={busy !== ""} onClick={() => void run("Redémarrer", () => api.reboot())}>{busy === "Redémarrer" ? "…" : t("Redémarrer")}</button>
          <button className="btn danger" disabled={busy !== ""} onClick={() => void run("Éteindre", () => api.shutdown())}>{busy === "Éteindre" ? "…" : t("Éteindre")}</button>
        </div>
      </div>
    </div>
  );
}

/** Écran de connexion quand un token d'accès est configuré (#97). */
function LoginScreen({ onOk }: { onOk: () => void }) {
  const [token, setToken] = useState("");
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    if (!token.trim() || busy) return;
    setBusy(true);
    setErr("");
    try {
      await api.authLogin(token.trim());
      onOk();
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
      setBusy(false);
    }
  };
  return (
    <div className="modal-bg">
      <div className="modal" style={{ width: 380 }} onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2><Icon name="wave" size={22} /> auris</h2>
        </div>
        <p className="dim">{t("Cette instance est protégée par un token d'accès.")}</p>
        <label>{t("Token d'accès")}
          <input type="password" value={token} autoFocus autoComplete="current-password"
            onChange={(e) => setToken(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && submit()} />
        </label>
        {err && <p className="dim" style={{ color: "#ff6b6b" }}>{err}</p>}
        <div className="modal-foot">
          <button className="btn" disabled={busy || !token.trim()} onClick={submit}>{busy ? "…" : t("Se connecter")}</button>
        </div>
      </div>
    </div>
  );
}

export default function App() {
  const [view, setView] = useState<View>("home");
  const [state, setState] = useState<PlayerState | null>(null);
  // Ref toujours à jour pour les raccourcis clavier (#176) : deux appuis rapides
  // ne doivent pas repartir d'un état périmé.
  const stateRef = useRef<PlayerState | null>(null);
  stateRef.current = state;
  const [sources, setSources] = useState<Source[]>([]);
  /** Dernières sondes de santé des sources (#117) — pastille de la sidebar (#144). */
  const [health, setHealth] = useState<Record<string, SourceHealth>>({});
  const [devices, setDevices] = useState<AudioDevice[]>([]);
  const [system, setSystem] = useState<SystemInfo | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  /** Statut du Flow (#120) : mix infini perso, jamais démarré automatiquement. */
  const [flow, setFlow] = useState<FlowStatus | null>(null);
  const [packs, setPacks] = useState<Packs | null>(null);
  const [favs, setFavs] = useState<Favorites>({ tracks: [], albums: [], artists: [] });
  const [pins, setPins] = useState<Pins>({ albums: [], playlists: [], radios: [] });
  const [stats, setStats] = useState<LibraryStats | null>(null);
  const [, setLocaleTick] = useState(0);
  const [alarms, setAlarms] = useState<AlarmsInfo | null>(null);
  const [browseSrc, setBrowseSrc] = useState<string | null>(null);
  // #186 : cible de navigation précise dans Parcourir (ex. dossier d'un résultat de recherche)
  const [browseTarget, setBrowseTarget] = useState<string | null>(null);
  // #186 : source de recherche déduite de la source sélectionnée dans Parcourir
  const [searchSource, setSearchSource] = useState("");
  // Serveurs UPnP/DLNA découverts sur le LAN (#11) — chargés en arrière-plan.
  const [upnpDevs, setUpnpDevs] = useState<UpnpDevice[]>([]);
  const [upnpScanning, setUpnpScanning] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [searchNonce, setSearchNonce] = useState(0);
  const [searchQ, setSearchQ] = useState("");
  const [searchOpen, setSearchOpen] = useState(false); // #473 : topbar en mode icône seule
  const searchInputRef = useRef<HTMLInputElement>(null);
  const [navOpen, setNavOpen] = useState(false);
  // Panneau « lecture en cours » (Pochette / Infos / Paroles) à droite de la vue.
  const [npOpen, setNpOpen] = useState(false);
  const [npTab, setNpTab] = useState<NpTab>("cover");
  // Navigation différée vers la bibliothèque (depuis l'accueil) : artiste/album à ouvrir.
  const [pendingArtist, setPendingArtist] = useState<{ id: string; name: string } | null>(null);
  const [pendingAlbum, setPendingAlbum] = useState<{ id: string; title: string; artist: string } | null>(null);
  const toastTimer = useRef<number | null>(null);
  const browserAudio = useRef(new BrowserAudio());
  // Token d'accès optionnel (#97) : écran de connexion si l'API répond 401.
  const [auth, setAuth] = useState<AuthStatus | null>(null);
  useEffect(() => {
    api.authStatus().then(setAuth).catch(() => setAuth({ required: false, authenticated: true }));
    const onUnauth = () => setAuth({ required: true, authenticated: false });
    window.addEventListener("auris:unauthorized", onUnauth);
    return () => window.removeEventListener("auris:unauthorized", onUnauth);
  }, []);

  // #496 : « Avis de mise à jour » auto au démarrage quand une version est
  // disponible, une fois par version — « Plus tard » persiste la version
  // ignorée en localStorage.
  useEffect(() => {
    if (auth?.required && !auth.authenticated) return;
    let dead = false;
    api.updateCheck()
      .then((i) => {
        if (dead || !i.update_available) return;
        if (dismissedUpdateVersion() === i.latest_version) return;
        setUpdateNotice(i);
      })
      .catch(() => {});
    return () => { dead = true; };
  }, [auth]);

  const say = useCallback((msg: string) => {
    setToast(msg);
    if (toastTimer.current) window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 4500);
  }, []);

  const refresh = useCallback(async () => {
    try {
      const [s, srcs, devs, sys, st, pk, fv, libStats, pn, fl, hl] = await Promise.all([
        api.state(), api.sources(), api.devices(), api.system(), api.settings(),
        api.packs().catch(() => null),
        api.favorites().catch(() => null),
        api.libraryStats().catch(() => null),
        api.pins().catch(() => null),
        api.flowStatus().catch(() => null),
        api.sourcesHealth().catch(() => null),
      ]);
      setState(s); setSources(srcs); setDevices(devs); setSystem(sys); setSettings(st); setPacks(pk);
      if (hl) { const m: Record<string, SourceHealth> = {}; for (const h of hl) m[h.source_id] = h; setHealth(m); }
      if (fv) setFavs(fv);
      if (libStats) setStats(libStats);
      if (pn) setPins(pn);
      if (fl) setFlow(fl);
    } catch { /* backend indisponible pour l'instant */ }
  }, []);

  // Découverte SSDP UPnP en arrière-plan (ne bloque pas le premier rendu) — #11.
  const scanUpnp = useCallback(async (force = false) => {
    setUpnpScanning(true);
    try { setUpnpDevs(await api.upnpDiscover(force)); }
    catch { /* SSDP indisponible : la section reste vide */ }
    finally { setUpnpScanning(false); }
  }, []);

  // #380: overlay « Connexion perdue » quand le backend redémarre (mise à jour) —
  // on sonde /api/state et on recharge la page dès que le serveur répond.
  const [connLost, setConnLost] = useState(false);

  useEffect(() => {
    refresh();
    scanUpnp();
    // #480 : en mode démo (preview Pages sans backend), pas de WebSocket.
    const ws = isDemo() ? null : new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws`);
    let disposed = false;
    if (ws) ws.onclose = () => { if (!disposed) setConnLost(true); };
    // Les événements « state » (horloge de position toutes les 500 ms) mettent à jour
    // l'état directement sans requêtes HTTP ; seuls les autres événements rechargent tout.
    if (ws) ws.onmessage = (e) => {
      try {
        const ev = JSON.parse(String(e.data));
        if (ev?.type === "state" && ev.payload) setState(ev.payload as PlayerState);
        // messages du moteur (erreur flux audio, bascule de sortie, alarmes…): toast + refresh
        else if (ev?.type === "message" && ev.payload?.message) { say(String(ev.payload.message)); refresh(); }
        else if (ev?.type) refresh();
        else setState(ev as PlayerState);
      } catch { refresh(); }
    };
    const iv = setInterval(refresh, 10000);
    return () => { disposed = true; ws?.close(); clearInterval(iv); };
  }, [refresh, say, scanUpnp]);

  // Redémarrage du backend (#380) : tant que /api/state ne répond pas, on reste
  // sur l'overlay ; dès que le serveur est de retour, on recharge la page.
  useEffect(() => {
    if (!connLost) return;
    const iv = setInterval(() => {
      fetch("/api/state").then((r) => { if (r.ok) location.reload(); }).catch(() => {});
    }, 2000);
    return () => clearInterval(iv);
  }, [connLost]);

  // Applique l'apparence (thème, accent, fond, taille du texte #178) au document à chaque changement.
  const appearance = settings?.appearance;
  // #435 : arrière-plan « Pochette (glow) » suit le morceau courant
  const coverGlowUrl = appearance?.background && isCoverBackground(appearance.background) && state?.current
    ? api.coverUrl(state.current.id)
    : null;
  useEffect(() => {
    if (appearance) applyAppearance(appearance);
    // Dépendances sur les champs primitifs : évite de réécrire les styles du document à chaque message WS.
  }, [appearance?.theme, appearance?.accent, appearance?.background, appearance?.text_scale]);

  // Thème « system » : re-applique en live si l'OS change de préférence clair/sombre.
  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: light)");
    const onChange = () => {
      if (appearance && appearance.theme === "system") applyAppearance(appearance);
    };
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, [appearance, coverGlowUrl]);

  // Langue de l'interface : charge le pack de langue (embarqué ou communautaire) puis re-render.
  const language = appearance?.language ?? "fr";
  useEffect(() => {
    let cancelled = false;
    loadLocalePack(language).then((pack) => {
      if (cancelled) return;
      setLocale(language, pack);
      setLocaleTick((x) => x + 1);
    });
    return () => { cancelled = true; };
  }, [language]);

  // « Jouer ici » : démarre/arrête le lecteur WebAudio selon la sortie active.
  useEffect(() => {
    if (state?.output_mode === "browser") browserAudio.current.start();
    else browserAudio.current.stop();
  }, [state?.output_mode]);

  // Indicateur hors-ligne (PWA #107) : le service worker sert le dernier état connu.
  const [online, setOnline] = useState(() => navigator.onLine);
  useEffect(() => {
    const up = () => setOnline(true);
    const down = () => setOnline(false);
    window.addEventListener("online", up);
    window.addEventListener("offline", down);
    return () => { window.removeEventListener("online", up); window.removeEventListener("offline", down); };
  }, []);

  // Minuterie de sommeil / réveil : sondage doux (5 s) pour le badge du lecteur.
  useEffect(() => {
    let dead = false;
    const load = async () => { try { const a = await api.alarms(); if (!dead) setAlarms(a); } catch { /* ignore */ } };
    load();
    const iv = setInterval(load, 5000);
    return () => { dead = true; clearInterval(iv); };
  }, []);

  // Statut DoP/WASAPI du DAC : on ne sonde que pendant la lecture d'une piste
  // DSD (c'est le seul cas où le réglage du DAC importe pour l'UI).
  const [dop, setDop] = useState<DopStatus | null>(null);
  const [spOpen, setSpOpen] = useState(false);
  const [powerOpen, setPowerOpen] = useState(false); // #436
  // #496 : avis de mise à jour auto au démarrage quand une version est disponible.
  const [updateNotice, setUpdateNotice] = useState<UpdateInfo | null>(null);
  const dsdCarrier = dopCarrier(state?.current_format ?? state?.current?.format);
  useEffect(() => {
    if (!dsdCarrier) { setDop(null); return; }
    let dead = false;
    const load = async () => { try { const d = await api.dopStatus(); if (!dead) setDop(d); } catch { /* ignore */ } };
    load();
    const iv = setInterval(load, 15000);
    return () => { dead = true; clearInterval(iv); };
  }, [dsdCarrier]);

  const act = useCallback(async (fn: () => Promise<unknown>, okMsg?: string) => {
    try { await fn(); if (okMsg) say(okMsg); await refresh(); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
  }, [refresh, say]);

  // PWA installable (#95) : bouton « Installer l'app » quand le navigateur émet
  // beforeinstallprompt (manifest + service worker déjà en place, #107).
  const [installEvt, setInstallEvt] = useState<BeforeInstallPromptEvent | null>(null);
  useEffect(() => {
    const h = (e: Event) => { e.preventDefault(); setInstallEvt(e as BeforeInstallPromptEvent); };
    const done = () => setInstallEvt(null);
    window.addEventListener("beforeinstallprompt", h);
    window.addEventListener("appinstalled", done);
    return () => {
      window.removeEventListener("beforeinstallprompt", h);
      window.removeEventListener("appinstalled", done);
    };
  }, []);

  // Media Session API — PWA installée / contrôles média du téléphone (#95) :
  // métadonnées du morceau + actions play/pause/précédent/suivant/seek.
  useEffect(() => {
    if (!("mediaSession" in navigator)) return;
    const cur = state?.current ?? null;
    navigator.mediaSession.playbackState =
      !state || state.status === "stopped" ? "none" : state.status === "playing" ? "playing" : "paused";
    navigator.mediaSession.metadata = cur
      ? new MediaMetadata({
          title: liveOverride(state?.is_live, state?.stream_title, cur.title),
          artist: state?.is_live ? t("Radio web") : cur.artist,
          album: state?.is_live ? cur.uri : cur.album,
          artwork: cur.has_cover ? [{ src: api.coverUrl(cur.id), sizes: "512x512", type: "image/png" }] : [],
        })
      : null;
    navigator.mediaSession.setActionHandler("play", () => { void act(() => api.resume()); });
    navigator.mediaSession.setActionHandler("pause", () => { void act(() => api.pause()); });
    navigator.mediaSession.setActionHandler("previoustrack", () => { void act(() => api.prev()); });
    navigator.mediaSession.setActionHandler("nexttrack", () => { void act(() => api.next()); });
    // seek relatif/absolu (barre de progression de l'écran de verrouillage)
    navigator.mediaSession.setActionHandler("seekbackward", (d) => {
      const off = d?.seekOffset ?? 10;
      void act(() => api.seek(Math.max(0, (state?.position_secs ?? 0) - off)));
    });
    navigator.mediaSession.setActionHandler("seekforward", (d) => {
      const off = d?.seekOffset ?? 10;
      const max = state?.duration_secs ?? Number.MAX_SAFE_INTEGER;
      void act(() => api.seek(Math.min(max, (state?.position_secs ?? 0) + off)));
    });
    navigator.mediaSession.setActionHandler("seekto", (d) => {
      const to = d?.seekTime;
      if (to != null) void act(() => api.seek(to));
    });
    if (state && state.duration_secs > 0 && state.status !== "stopped") {
      try {
        navigator.mediaSession.setPositionState({
          duration: state.duration_secs,
          position: Math.min(state.position_secs, state.duration_secs),
          playbackRate: 1,
        });
      } catch { /* Safari : setPositionState optionnel */ }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state?.current?.id, state?.current?.title, state?.status, state?.is_live, state?.stream_title,
      Math.round(state?.position_secs ?? 0), state?.duration_secs]);

  // Radio contextuelle d'un artiste (#78) — émise par les lignes de pistes.
  useEffect(() => {
    const h = (e: Event) => {
      const artist = (e as CustomEvent<string>).detail;
      if (!artist) return;
      act(async () => {
        const r = await api.playArtistRadio(artist);
        say(t("Radio « {tag} » lancée pour « {artist} » ({count} radios)", { tag: r.tag, artist: r.artist, count: r.count }));
      });
    };
    window.addEventListener("auris:artist-radio", h);
    return () => window.removeEventListener("auris:artist-radio", h);
  }, [act, say]);

  // Instant Mix (#105) — émis par les boutons « Mix » (piste, album, artiste).
  useEffect(() => {
    const h = (e: Event) => {
      const m = (e as CustomEvent<{ kind: "track" | "album" | "artist"; id: string }>).detail;
      if (!m?.id) return;
      act(async () => {
        const r = await api.mix(m.kind, m.id, 50);
        if (!r.tracks.length) {
          say(t("Aucun titre similaire dans la bibliothèque"));
          return;
        }
        await api.playQueue(r.tracks, 0);
        say(t("Mix lancé depuis « {name} » — {count} titres", { name: r.seed, count: r.tracks.length }));
      });
    };
    window.addEventListener("auris:mix", h);
    return () => window.removeEventListener("auris:mix", h);
  }, [act, say]);

  // Flow (#120) — émis par les boutons « Flow » (accueil + fiches artiste/album).
  useEffect(() => {
    const h = (e: Event) => {
      const m = (e as CustomEvent<{ kind?: "track" | "album" | "artist"; id?: string }>).detail;
      act(async () => {
        const r = await api.flowStart(m?.id ? { kind: m.kind ?? "track", id: m.id } : undefined);
        setFlow(r);
        say(t("Flow lancé — {count} titres depuis vos favoris et votre historique", { count: r.count ?? 0 }));
      });
    };
    window.addEventListener("auris:flow", h);
    return () => window.removeEventListener("auris:flow", h);
  }, [act, say]);

  const stopFlow = () => act(async () => {
    const r = await api.flowStop();
    setFlow(r);
    say(t("Flow arrêté"));
  });

  // Flow (#120) : refresh horaire de la file infinie, uniquement si actif ET en lecture.
  useEffect(() => {
    const iv = setInterval(() => {
      if (shouldRefreshFlow({ active: flow?.active ?? false, playing: state?.status === "playing", generatedAt: flow?.generated_at ?? null, now: Date.now() })) {
        api.flowRefresh().then(setFlow).catch(() => { /* refresh silencieux */ });
      }
    }, FLOW_TICK_MS);
    return () => clearInterval(iv);
  }, [flow?.active, flow?.generated_at, state?.status]);

  // Menu contextuel d'un morceau (#106) — émis par les lignes de TrackTable.
  const [trackMenu, setTrackMenu] = useState<{ track: Track; x: number; y: number } | null>(null);
  const [trackMenuSub, setTrackMenuSub] = useState<null | "playlists">(null);
  const [trackMenuPls, setTrackMenuPls] = useState<Playlist[]>([]);
  useEffect(() => {
    const h = (e: Event) => {
      const m = (e as CustomEvent<{ track: Track; x: number; y: number }>).detail;
      if (!m?.track) return;
      setTrackMenuSub(null);
      setTrackMenu(m);
    };
    window.addEventListener("auris:track-menu", h);
    return () => window.removeEventListener("auris:track-menu", h);
  }, []);
  useEffect(() => {
    if (!trackMenu) return;
    api.playlists().then(setTrackMenuPls).catch(() => {});
  }, [trackMenu]);

  // « Mix auto » (#106) : quand il ne reste plus qu'un titre après la piste en
  // cours, on complète la file avec un Instant Mix de la piste en cours.
  const [autoMix, setAutoMix] = useState(() => {
    try { return localStorage.getItem("auris:automix") === "1"; } catch { return false; }
  });
  const lastAutoMix = useRef<string | null>(null);
  // Actions rapides du panneau « Lecture en cours » (#175) — localStorage, resynchro live.
  const [qa, setQa] = useState<QuickActionId[]>(() => loadQuickActions());
  useEffect(() => {
    const onQa = () => setQa(loadQuickActions());
    window.addEventListener(QA_EVENT, onQa);
    return () => window.removeEventListener(QA_EVENT, onQa);
  }, []);

  const quickAction = async (id: QuickActionId) => {
    const cur = state?.current;
    try {
      if (id === "share" && cur) {
        const sh = await api.createShare("track", cur.id);
        const url = api.shareUrl(sh.token);
        await navigator.clipboard?.writeText(url).catch(() => {});
        say(t("Lien de partage copié : {url}", { url }));
      } else if (id === "add-playlist" && cur) {
        window.dispatchEvent(new CustomEvent("auris:track-menu", { detail: { track: cur, x: Math.max(8, window.innerWidth / 2 - 160), y: 140 } }));
        setTrackMenuSub("playlists");
      } else if (id === "play-here") {
        const next = state?.output_mode === "browser" ? "local" : "browser";
        await act(() => api.setOutput(next), next === "browser" ? t("Lecture dans ce navigateur") : t("Sortie : DAC local"));
      } else if (id === "record" && cur && state?.is_live) {
        const st = await api.recordStatus();
        if (st.recording) { await api.recordStop(); say(t("Enregistrement arrêté")); }
        else { await api.recordStart(cur.uri); say(t("Enregistrement démarré")); }
        await refresh();
      } else if (id === "karaoke") {
        updateSettings((s) => ({ ...s, playback: { ...s.playback, karaoke: !s.playback.karaoke } }));
      }
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
  };

  const toggleAutoMix = () => setAutoMix((v) => {
    const nv = !v;
    try { localStorage.setItem("auris:automix", nv ? "1" : "0"); } catch { /* stockage indisponible */ }
    if (!nv) lastAutoMix.current = null;
    say(nv ? t("Mix auto activé : la file se complète toute seule") : t("Mix auto désactivé"));
    return nv;
  });
  useEffect(() => {
    const cur = state?.current;
    const q = state?.queue ?? [];
    const idx = state?.queue_index ?? 0;
    if (queueRemaining(q, idx) > 1) lastAutoMix.current = null;
    if (!cur || !shouldAutoMix({ autoMix, current: cur, isLive: state?.is_live, queue: q, queueIndex: idx, lastMixId: lastAutoMix.current })) return;
    lastAutoMix.current = cur.id;
    void (async () => {
      try {
        const r = await api.mix("track", cur.id, 25);
        const uris = autoMixUris(r.tracks, cur.uri);
        if (uris.length) await api.queueAppend(uris);
      } catch { /* mix auto silencieux */ }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoMix, state?.current?.id, state?.queue_index, state?.queue.length, state?.is_live]);

  const updateSettings = async (patch: (s: Settings) => Settings, okMsg?: string) => {
    if (!settings) return;
    const next = patch(settings);
    try {
      const back = await api.updateSettings(next);
      setSettings(back);
      if (okMsg) say(okMsg);
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
  };

  // #439 : épingler/détacher une action rapide de l'Accueil (3 max, persistance settings)
  const toggleQuickAction = async (qa: string) => {
    if (!settings) return;
    const r = qaToggle(settings.home?.quick_actions ?? [], qa);
    if (r.full) { say(t("Vous pouvez épingler jusqu'à 3 actions rapides — retirez-en une pour faire de la place.")); return; }
    await updateSettings((s) => ({ ...s, home: { quick_actions: r.list } }), r.added ? t("Action rapide épinglée") : t("Action rapide retirée"));
  };

  const playTrack = (t: Track) => act(() => api.playTrack(t.id));
  const playAll = (tracks: Track[]) => act(() => api.playQueue(tracks, 0));
  const playUri = (u: string, title?: string) => act(() => api.play(u, title));

  /// Bascule un favori (piste/album/artiste) et resynchronise l'état local.
  const toggleFav = useCallback((kind: FavKind, id: string) => {
    act(async () => {
      await api.toggleFavorite(kind, id);
      setFavs(await api.favorites());
    });
  }, [act]);
  /// Bascule une épingle (album/playlist/radio) — #70.
  const togglePin = useCallback((kind: PinKind, id: string) => {
    act(async () => {
      await api.togglePin(kind, id);
      setPins(await api.pins());
    });
  }, [act]);
  // #186 : accepte un id de source (« nas ») ou un URI complet (« src://nas/dossier/… »)
  const openSource = (target: string) => {
    if (target.startsWith("src://")) {
      const rest = target.slice("src://".length);
      const slash = rest.indexOf("/");
      setBrowseSrc(slash < 0 ? rest : rest.slice(0, slash));
      setBrowseTarget(target);
    } else setBrowseSrc(target);
    setView("browse");
  };
  // Ouvre un serveur UPnP découvert à la racine de son ContentDirectory — #11.
  const openUpnp = (location: string) => { setBrowseSrc(`upnp://${location}/0`); setView("browse"); };
  // Recherche unique dans la topbar, contextuelle (#99) : live sur Bibliothèque et
  // Réglages, sinon (Entrée) bascule sur Bibliothèque avec la requête.
  // #186 : lancée depuis Parcourir avec une source sélectionnée -> recherche scopée à cette source.
  // #473 : la barre de la topbar se replie à chaque changement de vue.
  useEffect(() => { setSearchOpen(false); }, [view]);
  useEffect(() => { if (searchOpen) searchInputRef.current?.focus(); }, [searchOpen]);

  const globalSearch = () => {
    if (!searchQ.trim()) return;
    if (view === "browse" && browseSrc && !browseSrc.startsWith("upnp://")) setSearchSource(browseSrc);
    setSearchNonce((n) => n + 1);
    if (view !== "library" && view !== "settings") setView("library");
  };
  const onTopSearch = (v: string) => {
    setSearchQ(v);
    if (view === "library" || view === "settings" || view === "search") setSearchNonce((n) => n + 1);
  };
  const refreshDevices = useCallback(async () => {
    try { setDevices(await api.devices()); } catch { /* inchangé si erreur */ }
  }, []);

  // Mode affichage plein écran « de loin » (#42) : #display dans l'URL à l'ouverture, Échap pour sortir.
  const hashInit = useRef(false);
  useEffect(() => {
    const h = location.hash.replace(/^#\/?/, "");
    if (!hashInit.current) {
      hashInit.current = true;
      if (h === "display") setView("display");
      return;
    }
    if (view === "display" && h !== "display") history.replaceState(null, "", "#display");
    else if (view !== "display" && h === "display") history.replaceState(null, "", location.pathname + location.search);
  }, [view]);
  // Raccourcis clavier (#176, façon Nova) : Échap quitte le mode Affichage ;
  // sinon Espace/←/→/↑/↓/M pilotent le lecteur (sauf si l'utilisateur tape dans un champ).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        // a11y #216 + #434 : Échap ferme la couche ouverte — d'abord une modale
        // (clic synthétisé sur le scrim .modal-bg, qui porte onClick=onClose),
        // puis la vue zen (gérée par NowPlayingPanel), sinon mode Affichage,
        // sinon le panneau « Lecture en cours »
        const scrim = document.querySelector(".modal-bg");
        if (scrim) { scrim.dispatchEvent(new MouseEvent("click", { bubbles: true })); return; }
        if (view === "display") setView("home");
        else if (!document.querySelector(".zen[role='dialog']")) setNpOpen(false);
        return;
      }
      if (view === "display" || isEditableTarget(e.target)) return;
      const action = playerShortcut(e.key);
      const st = stateRef.current;
      if (!action || !st) return;
      e.preventDefault();
      // Mise à jour optimiste + synchrone de stateRef : deux raccourcis rapprochés
      // s'enchaînent depuis la dernière valeur connue même si le re-render n'a pas eu lieu.
      if (action.type === "toggle-play") {
        const playing = st.status === "playing";
        stateRef.current = { ...st, status: playing ? "paused" : "playing" };
        setState((s) => (s ? { ...s, status: playing ? "paused" : "playing" } : s));
        act(() => (playing ? api.pause() : api.resume()), playing ? t("Pause") : t("Lecture"));
      } else if (action.type === "seek") {
        if (st.is_live || st.duration_secs <= 0) return;
        const target = clampedSeek(st.position_secs, st.duration_secs, action.delta);
        stateRef.current = { ...st, position_secs: target };
        setState((s) => (s ? { ...s, position_secs: target } : s));
        act(() => api.seek(target), `${action.delta > 0 ? "+" : "-"}${Math.abs(action.delta)} s`);
      } else if (action.type === "volume") {
        const v = clampedVolume(st.volume, st.max_volume, action.delta);
        stateRef.current = { ...st, volume: v, muted: st.muted && v > 0 ? false : st.muted };
        setState((s) => (s ? { ...s, volume: v, muted: st.muted && v > 0 ? false : s.muted } : s));
        act(() => (st.muted && v > 0 ? api.mute(false).then(() => api.volume(v)) : api.volume(v)), `${t("Volume")} ${v} %`);
      } else if (action.type === "mute") {
        stateRef.current = { ...st, muted: !st.muted };
        setState((s) => (s ? { ...s, muted: !st.muted } : s));
        act(() => api.mute(!st.muted), st.muted ? t("Son rétabli") : t("Muet"));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [view, act]);

  // #177 : pendant la lecture, préfetch des chunks des vues probables
  // (file d'attente, sources, playlists, radios) pour une navigation instantanée.
  useEffect(() => {
    if (state?.status !== "playing") return;
    const id = window.setTimeout(() => {
      void import("./views/Queue");
      void import("./views/Sources");
      void import("./views/Playlists");
      void import("./views/Radios");
    }, 3000);
    return () => window.clearTimeout(id);
  }, [state?.status]);

  if (view === "display") {
    return <Suspense fallback={null}><DisplayView state={state} act={act} onExit={() => setView("home")} /></Suspense>;
  }

  // Token d'accès configuré et pas de session (#97) : écran de connexion.
  if (auth?.required && !auth.authenticated) {
    return <LoginScreen onOk={() => { setAuth({ required: true, authenticated: true }); location.reload(); }} />;
  }

  return (
    <div className="app">
      {coverGlowUrl && <div className="bg-glow" style={{ backgroundImage: `url("${coverGlowUrl}")` }} aria-hidden="true" />}
      <div className="main">
        <Sidebar view={view} open={navOpen} onClose={() => setNavOpen(false)}
          setView={(v) => { setView(v); setNavOpen(false); }}
          sources={sources} health={health} browseSrc={browseSrc}
          openSource={(id) => { openSource(id); setNavOpen(false); }}
          system={system} stats={stats} upnpDevs={upnpDevs} upnpScanning={upnpScanning}
          onScanUpnp={() => scanUpnp(true)} onOpenUpnp={(loc) => { openUpnp(loc); setNavOpen(false); }}
          alarms={alarms} onOpenPower={() => setPowerOpen(true)} />
        {navOpen && <div className="nav-backdrop show" onClick={() => setNavOpen(false)} />}
        <main className="content">
          <div className="topbar">
            <button className="icon-btn nav-toggle" aria-label={t("Menu")} onClick={() => setNavOpen(true)}><Icon name="menu" size={20} /></button>
            <div className="topbar-title">{view === "home" ? t("Accueil") : view === "library" ? t("Bibliothèque") : view === "browse" ? t("Parcourir") : view === "search" ? t("Recherche") : view === "radios" ? t("Radios") : view === "queue" ? t("File d'attente") : view === "playlists" ? t("Listes de lecture") : view === "favorites" ? t("Favoris") : view === "sources" ? t("Sources") : view === "multiroom" ? t("Multiroom") : view === "plugins" ? t("Plugins") : view === "downloads" ? t("Téléchargements") : t("Réglages")}</div>
            {/* #473 : icône seule ; au clic la barre se déploie. Visible seulement dans la
                bibliothèque et dans une source ouverte (la vue Recherche a son propre
                champ, Réglages aussi). */}
            {(view === "library" || (view === "browse" && !!browseSrc)) && (
              <div className={`topbar-search${searchOpen ? " open" : ""}`}>
                {searchOpen ? (
                  <>
                    <input ref={searchInputRef} type="text" placeholder={view === "library" ? t("Rechercher un titre, un album, un artiste…") : t("Rechercher un titre, un artiste…")} value={searchQ}
                      onChange={(e) => onTopSearch(e.target.value)}
                      onKeyDown={(e) => { if (e.key === "Enter") globalSearch(); if (e.key === "Escape") setSearchOpen(false); }} />
                    <button className="icon-btn" aria-label={t("Rechercher")} title={t("Rechercher")} onClick={globalSearch}><Icon name="search" size={18} /></button>
                  </>
                ) : (
                  <button className="icon-btn" aria-label={t("Rechercher")} title={t("Rechercher")} onClick={() => setSearchOpen(true)}><Icon name="search" size={18} /></button>
                )}
              </div>
            )}
          </div>
          <Suspense fallback={null}>
          {view === "home" && (
            <Home state={state} sources={sources} health={health} favs={favs} onToggleFav={toggleFav} pins={pins} onTogglePin={togglePin} playTrack={playTrack} playAll={playAll} openSource={openSource}
              openArtist={(a) => { setPendingArtist(a); setPendingAlbum(null); setView("library"); }}
              openAlbum={(a) => { setPendingAlbum(a); setPendingArtist(null); setView("library"); }}
              coverFlow={appearance?.theme === "classipod"} flowActive={flow?.active ?? false} onNavigate={(v) => setView(v)}
              quickActions={settings?.home?.quick_actions ?? []} onToggleQuickAction={toggleQuickAction} playRadio={(id) => act(() => api.playRadio(id))} />
          )}
          {view === "library" && (
            <Library playTrack={playTrack} playAll={playAll} playUri={playUri} openSource={openSource} say={say} refresh={refresh} searchNonce={searchNonce} searchQ={searchQ} onClearSearch={() => setSearchQ("")} searchSource={searchSource}
              favs={favs} onToggleFav={toggleFav} pins={pins} onTogglePin={togglePin}
              pendingArtist={pendingArtist} onPendingArtistDone={() => setPendingArtist(null)}
              pendingAlbum={pendingAlbum} onPendingAlbumDone={() => setPendingAlbum(null)} />
          )}
          {view === "favorites" && (
            <FavoritesView playTrack={playTrack} playAll={playAll} favs={favs} onToggleFav={toggleFav} pins={pins} onTogglePin={togglePin}
              openAlbum={(a) => { setPendingAlbum(a); setPendingArtist(null); setView("library"); }}
              openArtist={(a) => { setPendingArtist(a); setPendingAlbum(null); setView("library"); }} />
          )}
          {view === "browse" && <Browse sources={sources} src={browseSrc} upnpDevs={upnpDevs} health={health} onPickSource={(sid) => setBrowseSrc(sid)} playUri={playUri} act={act} say={say} pins={pins} onTogglePin={togglePin} quickActions={settings?.home?.quick_actions ?? []} onToggleQuickAction={toggleQuickAction}
            browseTarget={browseTarget} onBrowseTargetDone={() => setBrowseTarget(null)}
            onOpenAlbum={(a) => { setPendingAlbum(a); setPendingArtist(null); setView("library"); }} />}
          {view === "search" && <SearchView sources={sources} q0={searchQ} nonce={searchNonce} playTrack={playTrack} playAll={playAll} playUri={playUri} act={act} say={say}
            openAlbum={(a) => { setPendingAlbum(a); setPendingArtist(null); setView("library"); }}
            openArtist={(a) => { setPendingArtist(a); setPendingAlbum(null); setView("library"); }}
            openSource={openSource} favs={favs} onToggleFav={toggleFav} pins={pins} onTogglePin={togglePin} />}
          {view === "radios" && <Radios state={state} act={act} say={say} pins={pins} onTogglePin={togglePin} />}
          {view === "queue" && <Queue state={state} act={act} say={say} playAll={playAll} autoMix={autoMix} onToggleAutoMix={toggleAutoMix} flowActive={flow?.active ?? false} onStopFlow={stopFlow} onNavigate={(v) => setView(v)} />}
          {view === "playlists" && <Playlists act={act} say={say} playAll={playAll} playTrack={playTrack} pins={pins} onTogglePin={togglePin} />}
          {view === "sources" && <Sources sources={sources} refresh={refresh} say={say} />}
          {view === "multiroom" && <MultiroomView state={state} act={act} say={say} />}
          {view === "plugins" && <PluginsView act={act} say={say} settings={settings} updateSettings={updateSettings} />}
          {view === "downloads" && <Downloads act={act} />}
          {view === "settings" && <SettingsView settings={settings} updateSettings={updateSettings} say={say} refresh={refresh} packs={packs} searchQ={searchQ} onSearchQ={onTopSearch} system={system} />}
          </Suspense>
        </main>
        {npOpen && state?.current && (
          <NowPlayingPanel
            track={state.current}
            pos={state.position_secs}
            tab={npTab}
            setTab={setNpTab}
            onClose={() => setNpOpen(false)}
            isLive={state.is_live}
            streamTitle={state.stream_title}
            karaoke={settings?.playback.karaoke ?? false}
            karaokeIntensity={settings?.playback.karaoke_intensity ?? 70}
            onKaraoke={(v) => updateSettings((s) => ({ ...s, playback: { ...s.playback, karaoke: v } }))}
            onKaraokeIntensity={(v) => updateSettings((s) => ({ ...s, playback: { ...s.playback, karaoke_intensity: v } }))}
            quickActions={qa}
            onQuickAction={(id) => { void quickAction(id); }}
            playHere={state?.output_mode === "browser"}
          />
        )}
      </div>
      {dsdCarrier != null && dop && (
        <Suspense fallback={null}>
          <DopBanner carrier={dsdCarrier} dop={dop} deviceName={state?.audio_device ?? null} backend={state?.output_backend ?? null} say={say}
            onChanged={() => api.dopStatus().then(setDop).catch(() => {})} />
        </Suspense>
      )}
      <PlayerBar state={state} devices={devices} act={act} say={say} alarms={alarms} refreshDevices={refreshDevices} npOpen={npOpen} onToggleNp={() => setNpOpen((v) => !v)} onToggleDisplay={() => setView("display")} onOpenSignalPath={() => setSpOpen(true)} />
      {/* #428 : bottom tab bar façon Nova, visible sous 880px (CSS), la playerbar reste au-dessus. */}
      <TabBar view={view} setView={setView} />
      {spOpen && <Suspense fallback={null}><SignalPathModal onClose={() => setSpOpen(false)} onOpenSettings={() => { setSpOpen(false); setView("settings"); }} /></Suspense>}
      {powerOpen && <PowerModal onClose={() => setPowerOpen(false)} say={say} />}
      {updateNotice && (
        <UpdateModal initialInfo={updateNotice} initialPhase="ready" auto
          onClose={() => setUpdateNotice(null)}
          onInstalled={() => { void refresh(); }}
          say={say} />
      )}
      {installEvt && (
        <button className="btn sm install-btn" onClick={async () => {
          installEvt.prompt();
          const choice = await installEvt.userChoice;
          if (choice.outcome === "accepted") setInstallEvt(null);
        }}>
          <Icon name="download" size={16} /> {t("Installer l'app")}
        </button>
      )}
      {toast && <div className="toast">{toast}</div>}
      {!online && <div className="offline-banner">{t("Hors-ligne — affichage du dernier état connu (PWA)")}</div>}
      {connLost && (
        <div className="conn-lost">
          <div className="conn-lost-card">
            <div className="conn-lost-spin" aria-hidden="true" />
            <h2>{t("Connexion perdue")}</h2>
            <p className="dim">{t("Tentative de reconnexion à Auris…")}</p>
            <p className="dim">{t("Si l'appareil redémarre ou se met à jour, cela peut prendre quelques minutes.")}</p>
          </div>
        </div>
      )}
      {trackMenu && (
        <TrackMenu menu={trackMenu} sub={trackMenuSub} pls={trackMenuPls}
          onClose={() => setTrackMenu(null)} onSub={setTrackMenuSub} act={act} say={say}
          canDownload={(tr) => {
            const k = sources.find((sc) => sc.id === tr.source_id)?.kind ?? "";
            return !["local", "usb", "radio", "linein"].includes(k);
          }} />
      )}
    </div>
  );
}

