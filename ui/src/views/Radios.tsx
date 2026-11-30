import { Icon } from "../Icon";
import { api, fmtTime, type DirCountry, type DirSection, type DirStation, type DirTag, type PinKind, type Pins, type PlayerState, type PodcastEpisode, type PodcastFeed, type PodcastShow, type RadioEntry, type RadioList } from "../api";
import { t } from "../i18n";
import { useCallback, useEffect, useState } from "react";

type MenuTarget =
  | { kind: "entry"; entry: RadioEntry }
  | { kind: "station"; station: DirStation };
type RadioMenuState = { x: number; y: number; target: MenuTarget } | null;

type DirData = DirTag[] | DirCountry[] | DirStation[] | DirSection[];

// ---------- Plugins communautaires (#8) ----------


export function Radios({ state, act, say, pins, onTogglePin }: { state: PlayerState | null; act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>; say: (m: string) => void; pins: Pins; onTogglePin: (kind: PinKind, id: string) => void }) {
  const [list, setList] = useState<RadioList | null>(null);
  const [menu, setMenu] = useState<RadioMenuState>(null);
  const [view, setView] = useState("root");
  const [dir, setDir] = useState<{ view: string; data: DirData } | null>(null);
  const [dirLoading, setDirLoading] = useState(false);
  const [showAdd, setShowAdd] = useState(false);
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [adding, setAdding] = useState(false);
  const [brokenFav, setBrokenFav] = useState<Set<string>>(new Set());
  // podcasts (#81)
  const [podQuery, setPodQuery] = useState("");
  const [podSearch, setPodSearch] = useState("");
  const [podResults, setPodResults] = useState<PodcastShow[] | null>(null);
  const [podSubs, setPodSubs] = useState<PodcastShow[]>([]);
  const [podFeed, setPodFeed] = useState<{ url: string; data: PodcastFeed } | null>(null);
  const [podLoading, setPodLoading] = useState(false);

  const reloadSubs = useCallback(async () => {
    try { setPodSubs(await api.podcastSubscriptions()); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
  }, [say]);

  // recherche de podcasts (#81) — lancée quand on ouvre la vue ou on soumet
  useEffect(() => {
    if (view !== "podcasts") return;
    reloadSubs();
    let cancelled = false;
    setPodLoading(true);
    const run = async () => {
      try {
        const res = await api.podcasts(podSearch, 30);
        if (!cancelled) setPodResults(res);
      } catch (e) {
        if (!cancelled) say(e instanceof Error ? e.message : String(e));
      } finally {
        if (!cancelled) setPodLoading(false);
      }
    };
    run();
    return () => { cancelled = true; };
  }, [view, podSearch, say]);

  // chargement du flux RSS d'une émission (#81)
  useEffect(() => {
    if (!view.startsWith("podshow:")) return;
    const feedUrl = decodeURIComponent(view.slice(8));
    let cancelled = false;
    setPodLoading(true);
    api.podcastFeed(feedUrl)
      .then((data) => { if (!cancelled) setPodFeed({ url: feedUrl, data }); })
      .catch((e) => { if (!cancelled) say(e instanceof Error ? e.message : String(e)); })
      .finally(() => { if (!cancelled) setPodLoading(false); });
    return () => { cancelled = true; };
  }, [view, say]);

  const reload = useCallback(async () => {
    try { setList(await api.radios()); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
  }, [say]);

  useEffect(() => { reload(); }, [reload]);

  // chargement de la sous-vue annuaire (top/popular/genres/pays/recherche…)
  useEffect(() => {
    if (view === "root" || view === "pinned" || view === "fav" || view === "builtin" || view === "sources" || view === "podcasts" || view.startsWith("podshow:")) return;
    let cancelled = false;
    setDirLoading(true);
    const load = async () => {
      try {
        let data: DirData;
        if (view === "selection") data = await api.radiosSelection();
        else if (view === "genres") data = await api.radiosDirGenres();
        else if (view === "countries") data = await api.radiosDirCountries();
        else if (view === "top") data = await api.radiosDirStations("top");
        else if (view === "top500") data = await api.radiosDirStations("top", "", 500);
        else if (view === "popular") data = await api.radiosDirStations("popular");
        else if (view.startsWith("local:")) data = await api.radiosDirStations("country", view.slice(6));
        else if (view.startsWith("genre:")) data = await api.radiosDirStations("genre", view.slice(6));
        else if (view.startsWith("country:")) data = await api.radiosDirStations("country", view.slice(8));
        else if (view.startsWith("search:")) data = await api.radiosDirStations("search", view.slice(7));
        else return;
        if (!cancelled) setDir({ view, data });
      } catch (e) {
        if (!cancelled) say(e instanceof Error ? e.message : String(e));
      } finally {
        if (!cancelled) setDirLoading(false);
      }
    };
    load();
    return () => { cancelled = true; };
  }, [view, say]);

  const submit = async () => {
    if (!name.trim() || !url.trim() || adding) return;
    setAdding(true);
    try {
      setList(await api.addRadio(name.trim(), url.trim()));
      say(`Radio « ${name.trim()} » ajoutée aux favoris`);
      setName(""); setUrl(""); setShowAdd(false);
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
    finally { setAdding(false); }
  };

  const play = (r: RadioEntry) => act(() => api.playRadio(r.id), `Lecture de « ${r.name} »`);
  const playStation = (st: DirStation) => act(() => api.playRadioUrl(st.name, st.url), `Lecture de « ${st.name} »`);
  const targetUrl = (t: MenuTarget) => (t.kind === "entry" ? t.entry.url : t.station.url);
  const targetName = (t: MenuTarget) => (t.kind === "entry" ? t.entry.name : t.station.name);
  /// ID d'épingle d'une radio (#70) : id d'entrée, ou URL pour une station de l'annuaire.
  const targetPinId = (t: MenuTarget) => (t.kind === "entry" ? t.entry.id : t.station.url);
  const isPinned = (t: MenuTarget) => pins.radios.includes(targetPinId(t));
  const playTarget = (t: MenuTarget) => (t.kind === "entry" ? play(t.entry) : playStation(t.station));
  const isFavUrl = (u: string) => list?.favorites.some((f) => f.url === u) ?? false;
  const addFav = async (t: MenuTarget) => {
    try { setList(await api.addRadio(targetName(t), targetUrl(t))); say(`« ${targetName(t)} » ajouté aux favoris`); }
    catch (e) { say(e instanceof Error ? e.message : String(e)); }
  };
  const delFav = (r: RadioEntry) => act(async () => { setList(await api.deleteRadio(r.id)); }, `« ${r.name} » retirée des favoris`);

  const openMenu = (e: React.MouseEvent, target: MenuTarget) => {
    e.preventDefault(); e.stopPropagation();
    setMenu({ x: e.clientX, y: e.clientY, target });
  };
  const closeMenu = () => setMenu(null);

  const row = (r: RadioEntry) => {
    const current = state?.current?.uri === r.url;
    const liveTitle = current && state?.is_live ? state.stream_title : null;
    return (
      <div key={r.id} className={`browse-row ${current ? "playing" : ""}`} onClick={() => play(r)}
        onContextMenu={(ev) => openMenu(ev, { kind: "entry", entry: r })} title={r.url}>
        <span className="row-ico"><Icon name="radio" size={20} /></span>
        <span className="name">{r.name}</span>
        <span className="meta">{liveTitle ?? (current ? t("en direct") : r.url)}</span>
        <button className="icon-btn" title={t("Options")} onClick={(ev) => openMenu(ev, { kind: "entry", entry: r })}><Icon name="dots" size={18} /></button>
      </div>
    );
  };

  const stationRow = (st: DirStation) => {
    const current = state?.current?.uri === st.url;
    const liveTitle = current && state?.is_live ? state.stream_title : null;
    const parts = [
      st.codec ? `${st.codec.toUpperCase()}${st.bitrate > 0 ? ` ${st.bitrate}k` : ""}` : "",
      st.country,
      st.tags.split(",").map((t) => t.trim()).filter(Boolean).slice(0, 3).join(", "),
    ].filter(Boolean);
    const favBroken = st.favicon !== "" && brokenFav.has(st.favicon);
    return (
      <div key={st.id || st.url} className={`browse-row ${current ? "playing" : ""}`} onClick={() => playStation(st)}
        onContextMenu={(ev) => openMenu(ev, { kind: "station", station: st })} title={st.url}>
        <span className="row-ico">
          {st.favicon && !favBroken
            ? <img src={st.favicon} alt="" style={{ width: 20, height: 20, borderRadius: 4, objectFit: "cover" }}
                onError={() => setBrokenFav((s) => new Set(s).add(st.favicon))} />
            : <Icon name="radio" size={20} />}
        </span>
        <span className="name">{st.name}</span>
        <span className="meta">{liveTitle ?? (current ? t("en direct") : parts.join(" · "))}</span>
        <button className="icon-btn" title={t("Options")} onClick={(ev) => openMenu(ev, { kind: "station", station: st })}><Icon name="dots" size={18} /></button>
      </div>
    );
  };

  const tagRow = (tg: DirTag) => (
    <div key={tg.name} className="browse-row" onClick={() => setView(`genre:${tg.name}`)} title={tg.name}>
      <span className="row-ico"><Icon name="note" size={20} /></span>
      <span className="name">{tg.name}</span>
      <span className="meta">{t("{count} radio(s)", { count: tg.count })}</span>
    </div>
  );

  const countryRow = (c: DirCountry) => (
    <div key={c.code} className="browse-row" onClick={() => setView(`country:${c.code}`)} title={c.name}>
      <span className="row-ico"><Icon name="globe" size={20} /></span>
      <span className="name">{c.name}</span>
      <span className="meta">{c.code} · {t("{count} radio(s)", { count: c.count })}</span>
    </div>
  );

  // ---------- Podcasts (#81) ----------

  const subscribe = async (s: PodcastShow) => {
    try {
      setPodSubs(await api.podcastSubscribe({ feed_url: s.feed_url, title: s.title, artwork: s.artwork, author: s.author }));
      setPodResults((rs) => rs?.map((x) => (x.feed_url === s.feed_url ? { ...x, subscribed: true } : x)) ?? rs);
      say(t("« {title} » ajouté aux abonnements", { title: s.title }));
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
  };
  const unsubscribe = async (s: PodcastShow) => {
    try {
      setPodSubs(await api.podcastUnsubscribe(s.id));
      setPodResults((rs) => rs?.map((x) => (x.feed_url === s.feed_url ? { ...x, subscribed: false } : x)) ?? rs);
      say(t("« {title} » retiré des abonnements", { title: s.title }));
    } catch (e) { say(e instanceof Error ? e.message : String(e)); }
  };
  const playEpisode = (ep: PodcastEpisode, show: string) =>
    act(() => api.playPodcastEpisode({ url: ep.url, title: ep.title, show, duration_secs: ep.duration_secs }), `Lecture de « ${ep.title} »`);

  const showRow = (s: PodcastShow) => (
    <div key={s.id} className="browse-row" onClick={() => setView(`podshow:${encodeURIComponent(s.feed_url)}`)} title={s.feed_url}>
      <span className="row-ico">
        {s.artwork ? <img src={s.artwork} alt="" style={{ width: 20, height: 20, borderRadius: 4, objectFit: "cover" }} /> : <Icon name="podcast" size={20} />}
      </span>
      <span className="name">{s.title}</span>
      <span className="meta">{s.author}</span>
      <button className="icon-btn" title={s.subscribed ? t("Se désabonner") : t("S'abonner")}
        onClick={(ev) => { ev.stopPropagation(); s.subscribed ? unsubscribe(s) : subscribe(s); }}>
        <Icon name="heart" size={18} filled={s.subscribed} />
      </button>
    </div>
  );

  const episodeRow = (ep: PodcastEpisode, show: string) => {
    const current = state?.current?.uri === ep.url;
    const dur = ep.duration_secs ? fmtTime(ep.duration_secs) : "";
    return (
      <div key={ep.id} className={`browse-row ${current ? "playing" : ""}`} onClick={() => playEpisode(ep, show)} title={ep.url}>
        <span className="row-ico">
          {ep.image ? <img src={ep.image} alt="" style={{ width: 20, height: 20, borderRadius: 4, objectFit: "cover" }} /> : <Icon name="play" size={20} />}
        </span>
        <span className="name">{ep.title}</span>
        <span className="meta">{[ep.pub_date, dur].filter(Boolean).join(" · ")}{current ? ` · ${t("en lecture")}` : ""}</span>
        <button className="icon-btn" title={t("Lire")} onClick={(ev) => { ev.stopPropagation(); playEpisode(ep, show); }}><Icon name="play" size={18} /></button>
      </div>
    );
  };

  const podcastsView = () => (
    <>
      <form className="browse-row" style={{ cursor: "default" }} onSubmit={(e) => { e.preventDefault(); setPodSearch(podQuery.trim()); }}>
        <span className="row-ico"><Icon name="search" size={20} /></span>
        <input
          value={podQuery}
          onChange={(e) => setPodQuery(e.target.value)}
          placeholder={t("Rechercher un podcast…")}
          style={{ flex: 1, background: "transparent", border: "none", outline: "none", color: "inherit", font: "inherit" }}
        />
        <button className="icon-btn" type="submit" title={t("Rechercher")}><Icon name="search" size={18} /></button>
      </form>
      {podLoading && <div className="empty">{t("Chargement…")}</div>}
      {!podLoading && podSearch === "" && podSubs.length > 0 && (
        <>
          <h3 style={{ margin: "14px 4px 6px" }}>{t("Mes abonnements")}</h3>
          {podSubs.map(showRow)}
        </>
      )}
      {!podLoading && podSearch !== "" && podResults !== null && (
        podResults.length ? podResults.map(showRow) : <div className="empty">{t("Aucun podcast trouvé.")}</div>
      )}
      {!podLoading && podSearch === "" && podSubs.length === 0 && (
        <div className="empty">{t("Recherchez un podcast ou collez un flux RSS via « S'abonner » sur une émission.")}</div>
      )}
    </>
  );

  const podshowView = () => {
    const feed = podFeed && podFeed.url === decodeURIComponent(view.slice(8)) ? podFeed.data : null;
    if (podLoading || !feed) return <div className="empty">{t("Chargement du flux…")}</div>;
    return (
      <>
        {feed.artwork && <img src={feed.artwork} alt="" style={{ width: 72, height: 72, borderRadius: 8, objectFit: "cover", margin: "4px" }} />}
        {feed.episodes.length === 0
          ? <div className="empty">{t("Aucun épisode dans ce flux.")}</div>
          : feed.episodes.map((ep) => episodeRow(ep, feed.title))}
      </>
    );
  };

  const viewTitle = () => {
    if (view === "selection") return t("Sélection Auris");
    if (view === "pinned") return t("Radios épinglées");
    if (view === "fav") return t("Mes radios");
    if (view === "top") return t("Top radios");
    if (view === "top500") return t("Top 500 radios");
    if (view.startsWith("local:")) return t("Radios locales ({code})", { code: view.slice(6) });
    if (view === "builtin") return t("Radios par défaut");
    if (view === "sources") return t("Sources radio");
    if (view === "popular") return t("Radios populaires");
    if (view === "genres") return t("Par genre");
    if (view === "countries") return t("Par pays");
    if (view.startsWith("genre:")) return t("Genre : {name}", { name: view.slice(6) });
    if (view.startsWith("country:")) return t("Pays : {name}", { name: view.slice(8) });
    if (view.startsWith("search:")) return t("Recherche : {q}", { q: view.slice(7) });
    if (view === "podcasts") return t("Podcasts");
    if (view.startsWith("podshow:")) return podFeed?.url === decodeURIComponent(view.slice(8)) ? podFeed.data.title : t("Podcast");
    return t("Radios");
  };

  /// Code pays du navigateur (fr-FR -> FR) pour la tuile « Radios locales ».
  const localCountryCode = () => {
    try {
      const region = new Intl.Locale(navigator.language || "en").maximize().region;
      return (region || "").toUpperCase();
    } catch {
      return "";
    }
  };

  const tiles = [
    { id: "selection", icon: "sparkles", label: t("Sélection Auris"), sub: t("sélection éditoriale") },
    { id: "pinned", icon: "pin", label: t("Épinglées"), sub: t("{count} radio(s)", { count: pins.radios.length }) },
    { id: "fav", icon: "heart", label: t("Mes radios"), sub: t("{count} radio(s)", { count: list?.favorites.length ?? 0 }) },
    { id: "builtin", icon: "radio", label: t("Radios par défaut"), sub: t("{count} radio(s)", { count: list?.builtin.length ?? 0 }) },
    { id: "sources", icon: "server", label: t("Sources radio"), sub: t("{count} source(s)", { count: list?.sources.length ?? 0 }) },
    { id: "top", icon: "star", label: t("Top radios"), sub: t("les mieux notées") },
    { id: "top500", icon: "trophy", label: t("Top 500 radios"), sub: t("les mieux votées") },
    { id: "local", icon: "marker", label: t("Radios locales"), sub: localCountryCode() ? t("pays : {code}", { code: localCountryCode() }) : t("votre pays") },
    { id: "popular", icon: "flame", label: t("Radios populaires"), sub: t("les plus écoutées") },
    { id: "genres", icon: "note", label: t("Par genre"), sub: t("rock, jazz, classique…") },
    { id: "countries", icon: "globe", label: t("Par pays"), sub: t("du monde entier") },
    { id: "__artist", icon: "user", label: t("Radio d'artiste…"), sub: t("basée sur un artiste") },
    { id: "__search", icon: "search", label: t("Rechercher"), sub: t("par nom de radio") },
    { id: "__add", icon: "plus", label: t("Ajouter une radio"), sub: t("URL de flux personnalisée") },
    { id: "podcasts", icon: "podcast", label: t("Podcasts"), sub: t("recherche & abonnements") },
  ];

  const onTile = (id: string) => {
    if (id === "__artist") {
      const a = window.prompt(t("Radio basée sur quel artiste ?"));
      if (a && a.trim()) {
        const name = a.trim();
        act(async () => {
          const r = await api.playArtistRadio(name);
          say(t("Radio « {tag} » lancée pour « {artist} » ({count} radios)", { tag: r.tag, artist: r.artist, count: r.count }));
        });
      }
    } else if (id === "__search") {
      const q = window.prompt(t("Rechercher une radio (nom) :"));
      if (q && q.trim()) setView(`search:${q.trim()}`);
    } else if (id === "__add") {
      setShowAdd((v) => !v);
    } else if (id === "local") {
      const code = localCountryCode();
      if (!code) {
        say(t("Pays indétectable depuis le navigateur — utilisez « Par pays »."));
        setView("countries");
      } else {
        setView(`local:${code}`);
      }
    } else {
      setView(id);
    }
  };

  const pinnedEntries = (): RadioEntry[] => {
    if (!list) return [];
    const all = [...list.favorites, ...list.builtin, ...list.sources];
    return pins.radios
      .map((pid) => all.find((r) => r.id === pid))
      .filter((r): r is RadioEntry => !!r);
  };

  const subView = () => {
    if (!list) return <div className="empty">{t("Chargement…")}</div>;
    if (view === "pinned") {
      const entries = pinnedEntries();
      const urls = pins.radios.filter((pid) => !entries.some((r) => r.id === pid));
      return (
        <>
          {entries.length === 0 && urls.length === 0 && <div className="empty">{t("Aucune radio épinglée — menu ⋮ d'une radio puis « Épingler ».")}</div>}
          {entries.map(row)}
          {urls.map((u) => (
            <div key={u} className="browse-row" onClick={() => act(() => api.playRadioUrl(u, u), `Lecture de « ${u} »`)} title={u}>
              <span className="row-ico"><Icon name="radio" size={20} /></span>
              <span className="name">{u}</span>
              <span className="meta">{t("épinglée")}</span>
              <button className="icon-btn" title={t("Retirer des épingles")} onClick={(ev) => { ev.stopPropagation(); onTogglePin("radio", u); }}><Icon name="pin" size={16} filled /></button>
            </div>
          ))}
        </>
      );
    }
    if (view === "fav") return list.favorites.length ? list.favorites.map(row) : <div className="empty">{t("Aucune radio favorite — ajoutez-en via « Ajouter une radio » ou le menu ⋮ d'une radio.")}</div>;
    if (view === "builtin") return list.builtin.map(row);
    if (view === "sources") return list.sources.length ? list.sources.map(row) : <div className="empty">{t("Aucune source radio configurée.")}</div>;
    // vues podcasts (#81)
    if (view === "podcasts") return podcastsView();
    if (view.startsWith("podshow:")) return podshowView();

    // ne rend les données de l'annuaire que si elles correspondent à la vue courante
    const data = dir && dir.view === view ? dir.data : null;
    if (dirLoading || !data) return <div className="empty">{t("Chargement de l'annuaire…")}</div>;
    if (view === "selection") {
      const sections = data as DirSection[];
      return (
        <>
          {sections.map((sec) => (
            <div key={sec.name}>
              <h3 style={{ margin: "14px 4px 6px", textTransform: "capitalize" }}>{sec.name}</h3>
              {sec.stations.map(stationRow)}
            </div>
          ))}
        </>
      );
    }
    if (view === "genres") return (data as DirTag[]).map(tagRow);
    if (view === "countries") return (data as DirCountry[]).map(countryRow);
    const stations = data as DirStation[];
    return stations.length ? stations.map(stationRow) : <div className="empty">{t("Aucune radio trouvée.")}</div>;
  };

  return (
    <div>
      {view !== "root" && (
        <div className="toolbar">
          <button className="icon-btn" title={t("Retour")} onClick={() => setView("root")}><Icon name="back" size={18} /></button>
          <h2 style={{ margin: 0 }}>{viewTitle()}</h2>
        </div>
      )}

      {view === "root" && (
        <>
          {!list && <div className="empty">{t("Chargement…")}</div>}
          {list && (
            <div className="grid">
              {tiles.map((t) => (
                <div key={t.id} className="card" onClick={() => onTile(t.id)}>
                  <div className="cover"><Icon name={t.icon} size={44} /></div>
                  <div className="t">{t.label}</div>
                  <div className="s">{t.sub}</div>
                </div>
              ))}
            </div>
          )}
          {showAdd && (
            <div className="toolbar" style={{ marginTop: 16 }}>
              <input type="text" placeholder={t("Nom de la radio")} value={name} onChange={(e) => setName(e.target.value)} style={{ width: 180 }}
                onKeyDown={(e) => e.key === "Enter" && submit()} />
              <input type="text" placeholder={t("URL du flux (http://… / https://…)")} value={url} onChange={(e) => setUrl(e.target.value)} style={{ width: 340 }}
                onKeyDown={(e) => e.key === "Enter" && submit()} />
              <button className="btn sm" disabled={adding || !name.trim() || !url.trim()} onClick={submit}>
                <Icon name="plus" size={14} /> {adding ? t("Ajout…") : t("Ajouter")}
              </button>
            </div>
          )}
        </>
      )}

      {view !== "root" && subView()}

      {menu && (() => {
        const tgt = menu.target;
        return (
          <>
            <div className="menu-overlay" onClick={closeMenu} onContextMenu={(e) => { e.preventDefault(); closeMenu(); }} />
            <div className="ctx-menu" style={{ left: menu.x, top: menu.y }}>
              <div className="ctx-title">{targetName(tgt)}</div>
              <div className="ctx-item" onClick={() => { playTarget(tgt); closeMenu(); }}><Icon name="play" size={16} filled /> {t("Lire maintenant")}</div>
              <div className="ctx-item" onClick={() => { act(() => api.queueAddNext(targetUrl(tgt), targetName(tgt)), " lira juste après la piste en cours"); closeMenu(); }}><Icon name="next" size={16} /> {t("Lire ensuite")}</div>
              <div className="ctx-item" onClick={() => { act(() => api.queueAdd(targetUrl(tgt), targetName(tgt)), "Ajouté à la file d'attente"); closeMenu(); }}><Icon name="plus" size={16} /> {t("Ajouter à la file d'attente")}</div>
              {!isFavUrl(targetUrl(tgt)) && (
                <div className="ctx-item" onClick={() => { addFav(tgt); closeMenu(); }}><Icon name="heart" size={16} /> {t("Ajouter aux favoris")}</div>
              )}
              {tgt.kind === "entry" && tgt.entry.origin === "favorite" && (
                <div className="ctx-item" onClick={() => { delFav(tgt.entry); closeMenu(); }}><Icon name="trash" size={16} /> {t("Supprimer des favoris")}</div>
              )}
              <div className="ctx-item" onClick={() => { onTogglePin("radio", targetPinId(tgt)); closeMenu(); }}><Icon name="pin" size={16} filled={isPinned(tgt)} /> {isPinned(tgt) ? t("Retirer des épingles") : t("Épingler")}</div>
            </div>
          </>
        );
      })()}
    </div>
  );
}

// ---------- File d'attente ----------


