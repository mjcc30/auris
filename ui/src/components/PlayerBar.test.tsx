// Accessibilité de la barre de lecture (#216) : tout bouton doit avoir un nom
// accessible (WCAG 2.1 AA — 4.1.2). Un attribut title seul ne suffit pas : les
// boutons icon-only exigent un aria-label explicite.
// Rendu via react-dom/server (markup statique) : pas besoin de DOM.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { PlayerState, Source, Track } from "../api";

import { DeviceList } from "./DeviceList";
import { CastDeviceList, PlayerBar } from "./PlayerBar";

const track: Track = {
  id: "t1", title: "Titre", artist: "Artiste", album: "Album",
  album_artist: "Artiste", duration_secs: 3723, track_number: 1, disc_number: 1, year: 2024,
  genre: null, uri: "local://music/t1.flac", source_id: "local",
  format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 },
  size_bytes: 214000000, has_cover: false,
};

const base: PlayerState = {
  status: "playing", current: track, position_secs: 61, duration_secs: 3723,
  volume: 80, muted: false, repeat: "off", shuffle: false, queue: [track], queue_index: 0,
  audio_device: "DAC USB", current_format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 },
  max_volume: 100, volume_mode: "normal", output_mode: "local",
  output_backend: "cpal", is_live: false, stream_title: null,
};

const liveTrack: Track = { ...track, id: "r1", title: "FIP", uri: "http://stream.radio.fr/fip.mp3", format: null, duration_secs: null };

function renderBar(state: PlayerState | null, opts: { menuOpen?: boolean; castOpen?: boolean; moreOpen?: boolean; sources?: Source[] } = {}): string {
  return renderToStaticMarkup(
    <PlayerBar
      state={state}
      devices={[{ name: "DAC USB", is_default: true, sample_rates: [44100, 96000], supports_i24: true, supports_f32: true, max_channels: 2 }]}
      act={async (fn) => { await fn().catch(() => {}); }}
      say={() => {}}
      alarms={{ sleep_timer: 900, sleep_remaining_secs: 540, wake_time: "07:30" }}
      refreshDevices={async () => {}}
      npOpen={false}
      onToggleNp={() => {}}
      onToggleDisplay={() => {}}
      onOpenSignalPath={() => {}}
      sources={opts.sources}
      initialMenuOpen={opts.menuOpen ?? false}
      initialCastOpen={opts.castOpen ?? false}
      initialMoreOpen={opts.moreOpen ?? false}
    />
  );
}

const ENTITIES: Record<string, string> = { "&amp;": "&", "&lt;": "<", "&gt;": ">", "&quot;": '"', "&#39;": "'", "&nbsp;": " " };

function decode(s: string): string {
  return s.replace(/&(?:amp|lt|gt|quot|nbsp);|&#39;/g, (m) => ENTITIES[m] ?? m);
}

/** Contenu textuel d'un fragment de markup (balises retirées). */
function textContent(inner: string): string {
  return decode(inner.replace(/<[^>]*>/g, " ")).replace(/\s+/g, " ").trim();
}

interface Control { tag: string; attrs: string; inner: string; }

/** Extrait les contrôles du markup : <button>, [role="button"], <input>, <select>. */
function extractControls(html: string): Control[] {
  const out: Control[] = [];
  const openRe = /<(button|div|input|select)\b([^>]*?)>/g;
  let m: RegExpExecArray | null;
  while ((m = openRe.exec(html)) !== null) {
    const tag = m[1];
    const attrs = m[2];
    const isButton = tag === "button" || /role="button"/.test(attrs);
    if (tag === "input") { out.push({ tag, attrs, inner: "" }); continue; }
    if (!isButton && tag !== "select") continue;
    const closeTag = `</${tag}>`;
    const sameOpen = new RegExp(`<${tag}\\b`, "g");
    let depth = 1;
    let i = openRe.lastIndex;
    let inner = "";
    while (depth > 0 && i < html.length) {
      sameOpen.lastIndex = i;
      const no = sameOpen.exec(html);
      const nc = html.indexOf(closeTag, i);
      if (nc === -1) { i = html.length; break; }
      if (no && no.index < nc) { depth += 1; i = sameOpen.lastIndex; }
      else { depth -= 1; inner = html.slice(openRe.lastIndex, nc); i = nc + closeTag.length; }
    }
    out.push({ tag, attrs, inner });
    openRe.lastIndex = i;
  }
  return out;
}

/** Nom accessible : aria-label explicite, sinon contenu textuel (WCAG 4.1.2). */
function accessibleName(c: Control): string {
  const m = c.attrs.match(/aria-label="([^"]*)"/);
  if (m) return decode(m[1]).trim();
  return textContent(c.inner);
}

function isButtonControl(c: Control): boolean {
  return c.tag === "button" || /role="button"/.test(c.attrs);
}

function snippet(c: Control): string {
  return `<${c.tag}${c.attrs}>`.slice(0, 140);
}

const variants: [string, PlayerState | null][] = [
  ["lecture en cours", base],
  ["en pause", { ...base, status: "paused" }],
  ["flux live (webradio)", { ...base, current: liveTrack, is_live: true, stream_title: "Artiste — Titre en cours", position_secs: 1234, duration_secs: 0 }],
  ["aucune lecture (state null)", null],
  ["cast actif sur Salle TV (#28)", { ...base, output_mode: "cast", audio_device: "cast:Salle TV" }],
];

// variantes avec les menus ouverts (JSX des menus « ⋯ » et « Lire sur… » couvert)
const menuVariants: [string, PlayerState | null, { menuOpen?: boolean; castOpen?: boolean; moreOpen?: boolean }][] = [
  ["menu « Lire sur… » ouvert", base, { menuOpen: true }],
  ["menu « Lire sur… » + liste Cast ouverte (#28)", base, { menuOpen: true, castOpen: true }],
  ["menu « Lire sur… » ouvert, cast actif (#28)", { ...base, output_mode: "cast", audio_device: "cast:Salle TV" }, { menuOpen: true, castOpen: true }],
  ["menu « ⋯ » ouvert", base, { moreOpen: true }],
];

describe("PlayerBar — cluster droit allégé (#171)", () => {
  it("affichage/sortie/signal path/partage/périphérique regroupés dans le menu « ⋯ » ; volume + badge format restent en barre", () => {
    const html = renderBar(base);
    // le menu ⋯ est présent avec un nom accessible
    expect(html).toContain("options (affichage, sortie, signal path");
    // les actions déplacées ne sont plus dans la barre repliée
    expect(html).not.toContain("Signal path");
    expect(html).not.toContain("DAC par défaut");
    expect(html).not.toContain("plein écran « de loin »");
    // volume + badge format toujours visibles en barre
    expect(html).toContain('aria-label="Volume"');
    expect(html).toContain("96.0k · 24b");
  });
});

const castDev = { id: "manual:192.168.1.50:8009", name: "Salle TV", host: "192.168.1.50", port: 8009, model: "Chromecast Ultra", txt: [] };
const castStatus = (over: Partial<import("../api").CastStatus>): import("../api").CastStatus =>
  ({ available: true, scanning: false, devices: [castDev], active: null, log: [], error: null, ...over });

function renderCast(state: PlayerState | null, cast: import("../api").CastStatus | null): string {
  return renderToStaticMarkup(
    <CastDeviceList state={state} cast={cast} onScan={() => {}} onPick={() => {}} onStop={() => {}} />
  );
}

describe("CastDeviceList — menu « Caster » Chromecast (#28)", () => {
  it("liste les récepteurs détectés avec leur modèle", () => {
    const html = renderCast(base, castStatus({}));
    expect(html).toContain("Salle TV");
    expect(html).toContain("Chromecast Ultra");
    expect(html).toContain("Rechercher les appareils Cast");
  });

  it("état vide : aucun appareil détecté", () => {
    const html = renderCast(base, castStatus({ devices: [] }));
    expect(html).toContain("Aucun appareil Cast détecté");
  });

  it("scan en cours + cast désactivé", () => {
    expect(renderCast(base, castStatus({ scanning: true, devices: [] }))).toContain("Recherche en cours…");
    expect(renderCast(base, castStatus({ available: false }))).toContain("Cast désactivé dans les réglages");
  });

  it("récepteur actif marqué ✓ et bouton « Arrêter le cast » quand output_mode === \"cast\"", () => {
    const st = { ...base, output_mode: "cast" as const, audio_device: "cast:Salle TV" };
    const html = renderCast(st, castStatus({ active: { device: castDev, state: {} } }));
    expect(html).toContain("Salle TV");
    expect(html).toContain("✓");
    expect(html).toContain("Arrêter le cast");
  });

  it("pas de bouton « Arrêter le cast » en sortie locale", () => {
    const html = renderCast(base, castStatus({ active: { device: castDev, state: {} } }));
    expect(html).not.toContain("Arrêter le cast");
  });

  it("chaque bouton de la liste a un nom accessible (WCAG 4.1.2)", () => {
    for (const cast of [castStatus({}), castStatus({ devices: [] }), castStatus({ scanning: true, devices: [] }), castStatus({ available: false })]) {
      const boutons = extractControls(renderCast(base, cast)).filter(isButtonControl);
      const sansNom = boutons.filter((c) => !accessibleName(c)).map(snippet);
      expect(sansNom).toEqual([]);
    }
  });
});

describe("PlayerBar — menu « Lire sur… » ouvert (#28)", () => {
  it("affiche les tuiles de sortie dont « Caster » et la liste Cast quand elle est dépliée", () => {
    const html = renderBar(base, { menuOpen: true, castOpen: true });
    expect(html).toContain("Jouer ici");
    expect(html).toContain("Caster");
    expect(html).toContain("Appareils Cast (Chromecast)");
    expect(html).toContain("Rechercher les appareils Cast");
  });

  it("tuile « Cast actif ✓ » quand output_mode === \"cast\"", () => {
    const html = renderBar({ ...base, output_mode: "cast", audio_device: "cast:Salle TV" }, { menuOpen: true });
    expect(html).toContain("Cast actif ✓");
  });
});

describe("PlayerBar — badge Cast Chromecast (#28)", () => {
  it("affiche le nom du récepteur quand output_mode === \"cast\"", () => {
    const html = renderBar({ ...base, output_mode: "cast", audio_device: "cast:Salle TV" });
    expect(html).toContain("Salle TV");
  });

  it("pas de badge cast en sortie locale", () => {
    const html = renderBar(base);
    expect(html).not.toContain("Salle TV");
  });
});

describe("PlayerBar — accessibilité WCAG 2.1 AA (#216)", () => {
  it("chaque bouton a un nom accessible (aria-label ou contenu textuel non vide)", () => {
    for (const [label, state] of variants) {
      const boutons = extractControls(renderBar(state)).filter(isButtonControl);
      expect(boutons.length, `variante « ${label} » : aucun bouton rendu ?`).toBeGreaterThan(0);
      const sansNom = boutons.filter((c) => !accessibleName(c)).map(snippet);
      expect(sansNom, `boutons sans nom accessible (variante « ${label} »)`).toEqual([]);
    }
    for (const [label, state, opts] of menuVariants) {
      const boutons = extractControls(renderBar(state, opts)).filter(isButtonControl);
      const sansNom = boutons.filter((c) => !accessibleName(c)).map(snippet);
      expect(sansNom, `boutons sans nom accessible (variante « ${label} »)`).toEqual([]);
    }
  });

  it("les boutons icon-only ont un aria-label explicite (un title seul ne suffit pas)", () => {
    for (const [label, state] of variants) {
      const iconOnly = extractControls(renderBar(state)).filter((c) => isButtonControl(c) && !textContent(c.inner));
      expect(iconOnly.length, `variante « ${label} » : aucun bouton icon-only rendu ?`).toBeGreaterThan(0);
      const sansAriaLabel = iconOnly.filter((c) => !/aria-label="[^"]+"/.test(c.attrs)).map(snippet);
      expect(sansAriaLabel, `boutons icon-only sans aria-label (variante « ${label} »)`).toEqual([]);
    }
  });

  it("les champs range et select de la barre ont aussi un nom accessible", () => {
    for (const [label, state] of variants) {
      const champs = extractControls(renderBar(state)).filter((c) => c.tag === "input" || c.tag === "select");
      const sansNom = champs.filter((c) => !accessibleName(c)).map(snippet);
      expect(sansNom, `champs sans nom accessible (variante « ${label} »)`).toEqual([]);
    }
    // le select « Périphérique audio » du menu « ⋯ » est aussi nommé
    const champsMenu = extractControls(renderBar(base, { moreOpen: true })).filter((c) => c.tag === "select");
    const sansNom = champsMenu.filter((c) => !accessibleName(c)).map(snippet);
    expect(sansNom, "select du menu sans nom accessible").toEqual([]);
  });
});

describe("PlayerBar — shuffle et repeat (#562)", () => {
  it("repeat n'est pas actif tant que l'état est null ou off", () => {
    for (const st of [null, { ...base, repeat: "off" as const }]) {
      const html = renderBar(st);
      const repeatBtn = extractControls(html).find((c) => c.attrs.includes("ctl-repeat"));
      expect(repeatBtn).toBeDefined();
      expect(repeatBtn!.attrs).not.toContain("active");
      expect(repeatBtn!.attrs).toContain('aria-pressed="false"');
      expect(repeatBtn!.attrs).toContain('data-repeat="off"');
    }
  });

  it("distingue visuellement repeat all et repeat one", () => {
    const allHtml = renderBar({ ...base, repeat: "all" });
    const oneHtml = renderBar({ ...base, repeat: "one" });
    const allBtn = extractControls(allHtml).find((c) => c.attrs.includes("ctl-repeat"))!;
    const oneBtn = extractControls(oneHtml).find((c) => c.attrs.includes("ctl-repeat"))!;
    expect(allBtn.attrs).toContain("active");
    expect(allBtn.attrs).toContain('aria-pressed="true"');
    expect(allBtn.attrs).toContain('data-repeat="all"');
    expect(oneBtn.attrs).toContain("active");
    expect(oneBtn.attrs).toContain('aria-pressed="true"');
    expect(oneBtn.attrs).toContain('data-repeat="one"');
    expect(oneBtn.inner).not.toBe(allBtn.inner);
  });

  it("expose aria-pressed et la classe active sur shuffle", () => {
    const offBtn = extractControls(renderBar({ ...base, shuffle: false })).find((c) => c.attrs.includes("ctl-shuffle"))!;
    const onBtn = extractControls(renderBar({ ...base, shuffle: true })).find((c) => c.attrs.includes("ctl-shuffle"))!;
    expect(offBtn.attrs).not.toContain("active");
    expect(offBtn.attrs).toContain('aria-pressed="false"');
    expect(onBtn.attrs).toContain("active");
    expect(onBtn.attrs).toContain('aria-pressed="true"');
  });
});

describe("DeviceList — autres appareils (#668)", () => {
  const clients = { clients: [{ id: "me", name: "Chrome · Windows" }, { id: "ipad", name: "Safari · iPad" }], target: "ipad" };
  it("liste le DAC du serveur et les autres appareils, sans celui-ci, cible cochée", () => {
    const html = renderToStaticMarkup(
      <DeviceList state={{ ...base, output_mode: "browser" }} clients={clients} me="me" onPick={() => {}} />,
    );
    expect(html).toContain("Sortie du serveur (DAC)");
    expect(html).toContain("Safari · iPad ✓");
    expect(html).not.toContain("Chrome · Windows");
  });
  it("sans autre appareil ouvert : message explicite, DAC coché en sortie locale", () => {
    const html = renderToStaticMarkup(
      <DeviceList state={base} clients={{ clients: [{ id: "me", name: "Chrome · Windows" }], target: null }} me="me" onPick={() => {}} />,
    );
    expect(html).toContain("Sortie du serveur (DAC) ✓");
    expect(html).toContain("Aucun autre appareil avec Auris ouvert");
  });
});

describe("badge de la copie résolue d'un titre Spotify (#833)", () => {
  const spotifyTrack: Track = { ...track, id: "sp1", uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT", source_id: "spotify", format: null };
  const resolved = { uri: "src://mock-archive/file/x.mp3", source_id: "mock-archive", source_name: "Internet Archive", origin: "search" as const };
  const sources: Source[] = [{ id: "mock-archive", name: "Internet Archive", enabled: true, kind: "archive" }];

  it("affiche le badge de la copie jouée dans la barre de lecture", () => {
    const html = renderBar({ ...base, current: spotifyTrack, resolved }, { sources });
    expect(html).toContain("src-badge");
    expect(html).toContain("Spotify → Internet Archive (copie trouvée)");
  });

  it("distingue une copie choisie par l'utilisateur", () => {
    const html = renderBar({ ...base, current: spotifyTrack, resolved: { ...resolved, origin: "chosen" } }, { sources });
    expect(html).toContain("Spotify → Internet Archive (copie choisie)");
  });

  it("pas de badge sans copie résolue connue", () => {
    const html = renderBar({ ...base, current: spotifyTrack }, { sources });
    expect(html).not.toContain("src-badge");
  });

  it("pas de badge pour une piste non Spotify", () => {
    const html = renderBar({ ...base, resolved }, { sources });
    expect(html).not.toContain("src-badge");
  });

  it("shows the badge of the copy of a Deezer title (#1217)", () => {
    const deezerTrack: Track = { ...track, id: "dz1", uri: "src://dz/track/1", source_id: "dz", format: null };
    const html = renderBar({ ...base, current: deezerTrack, resolved }, { sources: [...sources, { id: "dz", name: "My Deezer", enabled: true, kind: "deezer" }] });
    expect(html).toContain("src-badge");
    expect(html).toContain("Deezer → Internet Archive (copie trouvée)");
  });
});
