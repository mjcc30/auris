import { Icon } from "../Icon";
import { ContextMenu } from "../components/ContextMenu";
import { api, fmtTime, type DirCountry, type DirSection, type DirStation, type DirTag, type PlayerState, type PodcastEpisode, type PodcastShow, type RadioEntry } from "../api";
import { t } from "../i18n";
import { nowPlaying, playingProps } from "../nowPlaying";
import { query, useCached, useSayError } from "../pageCache";
import { forgetPlace, useKept, usePlace } from "../usePlace";
import type { Say } from "../components/Toast";
import { useState } from "react";

type MenuTarget =
  | { kind: "entry"; entry: RadioEntry }
  | { kind: "station"; station: DirStation };
type RadioMenuState = { x: number; y: number; target: MenuTarget } | null;

type DirData = DirTag[] | DirCountry[] | DirStation[] | DirSection[];

/** Sections read from the radio directory: the others come from Auris itself. */
const isDirectory = (view: string) => !["root", "fav", "builtin", "sources", "podcasts"].includes(view) && !view.startsWith("podshow:");

/** A section of the radio directory, an outside service. */
const stationsOf = query((view: string) => `stations/${view}`, 300_000, (view): Promise<DirData> => {
  if (view === "selection") return api.radiosSelection();
  if (view === "genres") return api.radiosDirGenres();
  if (view === "countries") return api.radiosDirCountries();
  if (view === "top500") return api.radiosDirStations("top", "", 500);
  const [kind, ...value] = view.split(":"); // top, popular, local:FR, genre:rock, country:FR, search:name
  return api.radiosDirStations(kind === "local" ? "country" : kind, value.join(":"));
});

export function Radios({ state, act, say }: { state: PlayerState | null; act: (fn: () => Promise<unknown>, ok?: string) => Promise<void>; say: Say }) {
  const radios = useCached(api.radios);
  const list = radios.data;
  const [menu, setMenu] = useState<RadioMenuState>(null);
  const [view, keepView] = useKept("radios.view", "root");
  /** Opens a section at its top; the way back finds the tiles where they were. */
  const setView = (next: string) => { if (next !== "root") forgetPlace(`radios/${next}`); keepView(next); };
  const directory = useCached(isDirectory(view) ? stationsOf : null, view);
  const [showAdd, setShowAdd] = useState(false);
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [adding, setAdding] = useState(false);
  const [brokenFav, setBrokenFav] = useState<Set<string>>(new Set());
  // podcasts (#81)
  const [podSearch, setPodSearch] = useKept("podcasts.search", "");
  const [podQuery, setPodQuery] = useState(podSearch);
  const found = useCached(view === "podcasts" && podSearch ? api.podcasts : null, podSearch);
  const subs = useCached(view === "podcasts" ? api.podcastSubscriptions : null);
  const isSubscribed = (s: PodcastShow) => subs.data?.some((x) => x.feed_url === s.feed_url) ?? s.subscribed;
  const feedUrl = view.startsWith("podshow:") ? decodeURIComponent(view.slice(8)) : null;
  const feed = useCached(feedUrl === null ? null : api.podcastFeed, feedUrl ?? "");
  // The page shown and its data
  const shown = view === "podcasts" ? (podSearch ? found : subs) : feedUrl !== null ? feed : isDirectory(view) ? directory : radios;
  useSayError(say, radios, shown);
  usePlace(`radios/${view}`, shown.data !== null);

  const submit = async () => {
    if (!name.trim() || !url.trim() || adding) return;
    setAdding(true);
    try {
      await api.addRadio(name.trim(), url.trim());
      say(`Radio « ${name.trim()} » ajoutée aux favoris`);
      setName(""); setUrl(""); setShowAdd(false);
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
    finally { setAdding(false); }
  };

  const play = (r: RadioEntry) => act(() => api.playRadio(r.id), `Lecture de « ${r.name} »`);
  const playStation = (st: DirStation) => act(() => api.playRadioUrl(st.name, st.url), `Lecture de « ${st.name} »`);
  const targetUrl = (t: MenuTarget) => (t.kind === "entry" ? t.entry.url : t.station.url);
  const targetName = (t: MenuTarget) => (t.kind === "entry" ? t.entry.name : t.station.name);
  const playTarget = (t: MenuTarget) => (t.kind === "entry" ? play(t.entry) : playStation(t.station));
  const isFavUrl = (u: string) => list?.favorites.some((f) => f.url === u) ?? false;
  const addFav = async (t: MenuTarget) => {
    try { await api.addRadio(targetName(t), targetUrl(t)); say(`« ${targetName(t)} » ajouté aux favoris`); }
    catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
  };
  const delFav = (r: RadioEntry) => act(() => api.deleteRadio(r.id),`« ${r.name} » retirée des favoris`);

  const openMenu = (e: React.MouseEvent, target: MenuTarget) => {
    e.preventDefault(); e.stopPropagation();
    setMenu({ x: e.clientX, y: e.clientY, target });
  };
  const closeMenu = () => setMenu(null);

  // #903: nothing while stopped; a list may repeat a stream, one row is marked.
  const playing = nowPlaying(state);

  const row = (r: RadioEntry, i: number, list: RadioEntry[]) => {
    const current = playing?.uri === r.url;
    const liveTitle = current && state?.is_live ? state.stream_title : null;
    return (
      <div key={r.id} {...playingProps(current && list.findIndex((x) => x.url === r.url) === i, "browse-row two-line")} onClick={() => play(r)}
        onContextMenu={(ev) => openMenu(ev, { kind: "entry", entry: r })} title={r.url}>
        <span className="row-ico"><Icon name="radio" size={20} /></span>
        <span className="name">{r.name}</span>
        <span className="meta">{liveTitle ?? (current ? t("en direct") : r.url)}</span>
        <button className="icon-btn" title={t("Options")} onClick={(ev) => openMenu(ev, { kind: "entry", entry: r })}><Icon name="dots" size={18} /></button>
      </div>
    );
  };

  const stationRow = (st: DirStation, i: number, list: DirStation[]) => {
    const current = playing?.uri === st.url;
    const liveTitle = current && state?.is_live ? state.stream_title : null;
    const parts = [
      st.codec ? `${st.codec.toUpperCase()}${st.bitrate > 0 ? ` ${st.bitrate}k` : ""}` : "",
      st.country,
      st.tags.split(",").map((t) => t.trim()).filter(Boolean).slice(0, 3).join(", "),
    ].filter(Boolean);
    const favBroken = st.favicon !== "" && brokenFav.has(st.favicon);
    return (
      <div key={st.id || st.url} {...playingProps(current && list.findIndex((x) => x.url === st.url) === i, "browse-row two-line")} onClick={() => playStation(st)}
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
      await api.podcastSubscribe({ feed_url: s.feed_url, title: s.title, artwork: s.artwork, author: s.author });
      say(t("« {title} » ajouté aux abonnements", { title: s.title }));
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
  };
  const unsubscribe = async (s: PodcastShow) => {
    try {
      await api.podcastUnsubscribe(s.id);
      say(t("« {title} » retiré des abonnements", { title: s.title }));
    } catch (e) { say(e instanceof Error ? e.message : String(e), "error"); }
  };
  const playEpisode = (ep: PodcastEpisode, show: string) =>
    act(() => api.playPodcastEpisode({ url: ep.url, title: ep.title, show, duration_secs: ep.duration_secs }), `Lecture de « ${ep.title} »`);

  const showRow = (s: PodcastShow) => (
    <div key={s.id} className="browse-row two-line" onClick={() => setView(`podshow:${encodeURIComponent(s.feed_url)}`)} title={s.feed_url}>
      <span className="row-ico">
        {s.artwork ? <img src={s.artwork} alt="" style={{ width: 20, height: 20, borderRadius: 4, objectFit: "cover" }} /> : <Icon name="podcast" size={20} />}
      </span>
      <span className="name">{s.title}</span>
      <span className="meta">{s.author}</span>
      <button className="icon-btn" title={isSubscribed(s) ? t("Se désabonner") : t("S'abonner")}
        onClick={(ev) => { ev.stopPropagation(); isSubscribed(s) ? unsubscribe(s) : subscribe(s); }}>
        <Icon name="heart" size={18} filled={isSubscribed(s)} />
      </button>
    </div>
  );

  const episodeRow = (ep: PodcastEpisode, show: string, i: number, list: PodcastEpisode[]) => {
    const current = playing?.uri === ep.url;
    const dur = ep.duration_secs ? fmtTime(ep.duration_secs) : "";
    return (
      <div key={ep.id} {...playingProps(current && list.findIndex((x) => x.url === ep.url) === i, "browse-row two-line")} onClick={() => playEpisode(ep, show)} title={ep.url}>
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
      {!shown.data && !shown.error && <div className="empty">{t("Chargement…")}</div>}
      {podSearch === "" && !!subs.data?.length && (
        <>
          <h3 style={{ margin: "14px 4px 6px" }}>{t("Mes abonnements")}</h3>
          {subs.data.map(showRow)}
        </>
      )}
      {podSearch !== "" && found.data && (
        found.data.length ? found.data.map(showRow) : <div className="empty">{t("Aucun podcast trouvé.")}</div>
      )}
      {podSearch === "" && (subs.data ? subs.data.length === 0 : subs.error) && (
        <div className="empty">{t("Recherchez un podcast ou collez un flux RSS via « S'abonner » sur une émission.")}</div>
      )}
    </>
  );

  const podshowView = () => {
    const { data } = feed;
    if (!data) return <div className="empty">{t("Chargement du flux…")}</div>;
    return (
      <>
        {data.artwork && <img src={data.artwork} alt="" style={{ width: 72, height: 72, borderRadius: 8, objectFit: "cover", margin: "4px" }} />}
        {data.episodes.length === 0
          ? <div className="empty">{t("Aucun épisode dans ce flux.")}</div>
          : data.episodes.map((ep, i, list) => episodeRow(ep, data.title, i, list))}
      </>
    );
  };

  const viewTitle = () => {
    if (view === "selection") return t("Sélection Auris");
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
    if (view.startsWith("podshow:")) return feed.data?.title ?? t("Podcast");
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
        say(t("Pays indétectable depuis le navigateur — utilisez « Par pays »."), "error");
        setView("countries");
      } else {
        setView(`local:${code}`);
      }
    } else {
      setView(id);
    }
  };

  const subView = () => {
    if (!list) return <div className="empty">{t("Chargement…")}</div>;
    if (view === "fav") return list.favorites.length ? list.favorites.map(row) : <div className="empty">{t("Aucune radio favorite — ajoutez-en via « Ajouter une radio » ou le menu ⋮ d'une radio.")}</div>;
    if (view === "builtin") return list.builtin.map(row);
    if (view === "sources") return list.sources.length ? list.sources.map(row) : <div className="empty">{t("Aucune source radio configurée.")}</div>;
    // vues podcasts (#81)
    if (view === "podcasts") return podcastsView();
    if (view.startsWith("podshow:")) return podshowView();

    const { data } = directory;
    if (!data) return <div className="empty">{t("Chargement de l'annuaire…")}</div>;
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
                  <div className="cover"><Icon name={t.icon} size={32} /></div>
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
          <ContextMenu x={menu.x} y={menu.y} title={targetName(tgt)} onClose={closeMenu}>
            <div className="ctx-item" onClick={() => { playTarget(tgt); closeMenu(); }}><Icon name="play" size={16} filled /> {t("Lire maintenant")}</div>
              <div className="ctx-item" onClick={() => { act(() => api.queueAddNext(targetUrl(tgt), targetName(tgt)), " lira juste après la piste en cours"); closeMenu(); }}><Icon name="next" size={16} /> {t("Lire ensuite")}</div>
              <div className="ctx-item" onClick={() => { act(() => api.queueAdd(targetUrl(tgt), targetName(tgt)), "Ajouté à la file d'attente"); closeMenu(); }}><Icon name="plus" size={16} /> {t("Ajouter à la file d'attente")}</div>
              {!isFavUrl(targetUrl(tgt)) && (
                <div className="ctx-item" onClick={() => { addFav(tgt); closeMenu(); }}><Icon name="heart" size={16} /> {t("Ajouter aux favoris")}</div>
              )}
              {tgt.kind === "entry" && tgt.entry.origin === "favorite" && (
                <div className="ctx-item" onClick={() => { delFav(tgt.entry); closeMenu(); }}><Icon name="trash" size={16} /> {t("Supprimer des favoris")}</div>
              )}
          </ContextMenu>
        );
      })()}
    </div>
  );
}

// ---------- File d'attente ----------


