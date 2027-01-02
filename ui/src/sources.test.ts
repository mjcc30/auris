import { describe, expect, it } from "vitest";

import type { Source } from "./api";
import { allSourcesEntries, albumFolderUri, autoListView, copyIconName, copyPageUrl, editorialRails, groupRootEntries, hasFolderCovers, hasRemoteCovers, isDeezerExcerpt, isScannableKind, keepEditedFields, kindBlurb, kindIconName, kindLabel, resolvedCopyLabel, sourceBadge, showYoutubeTab, sourceCardSub, sourceIdFromUri, archiveItemId, isArchiveItemUri, STREAMING_KINDS} from "./sources";

describe("kindIconName", () => {
  it("mappe les kinds connus vers une icône distincte (#767)", () => {
    expect(kindIconName("local")).toBe("folder");
    expect(kindIconName("usb")).toBe("usb");
    expect(kindIconName("smb")).toBe("server");
    expect(kindIconName("upnp")).toBe("server");
    expect(kindIconName("radio")).toBe("radio");
    expect(kindIconName("http")).toBe("link");
    expect(kindIconName("archive")).toBe("archive");
    expect(kindIconName("deezer")).toBe("deezer");
    expect(kindIconName("qobuz")).toBe("qobuz");
    expect(kindIconName("tidal")).toBe("tidal");
    expect(kindIconName("jamendo")).toBe("globe");
    expect(kindIconName("youtube")).toBe("play");
    const distinctKinds = ["local", "usb", "smb", "archive", "deezer", "qobuz", "tidal", "jamendo", "youtube", "radio", "http"];
    const icons = distinctKinds.map(kindIconName);
    expect(new Set(icons).size).toBe(distinctKinds.length);
  });

  it("retombe sur « folder » pour un kind inconnu", () => {
    expect(kindIconName("inconnu")).toBe("folder");
    expect(kindIconName("")).toBe("folder");
  });
});

describe("kindLabel", () => {
  it("libelle les kinds connus", () => {
    expect(kindLabel("smb")).toBe("SMB · CIFS");
    expect(kindLabel("usb")).toBe("USB");
  });

  it("retombe sur « Dossier local » sinon", () => {
    expect(kindLabel("local")).toBe("Dossier local");
    expect(kindLabel("kind_inconnu")).toBe("Dossier local");
  });
});

describe("allSourcesEntries (#160 racine « Toutes les sources »)", () => {
  const mk = (id: string, name: string, enabled: boolean, kind = "smb") => ({ id, name, enabled, kind });

  it("liste chaque source active comme un dossier src://<id>/", () => {
    const entries = allSourcesEntries([mk("local", "Ma musique", true, "local"), mk("nas", "NAS", true), mk("jam", "Jamendo", false, "jamendo")], []);
    expect(entries.map((e) => e.uri)).toEqual(["src://local/", "src://nas/"]);
    expect(entries.every((e) => e.is_dir && !e.is_audio)).toBe(true);
    expect(entries[0].name).toBe("Ma musique");
  });

  it("ajoute les serveurs UPnP découverts", () => {
    const entries = allSourcesEntries([], [{ friendly_name: "DS918+", location: "192.168.1.10:8200", base_url: "", content_directory_control: "" }]);
    expect(entries).toHaveLength(1);
    expect(entries[0].uri).toBe("upnp://192.168.1.10:8200");
  });

  it("sourceIdFromUri inverse allSourcesEntries et extrait le premier segment (#767)", () => {
    expect(sourceIdFromUri("src://nas/")).toBe("nas");
    expect(sourceIdFromUri("src://nas")).toBe("nas");
    expect(sourceIdFromUri("src://local/")).toBe("local");
    expect(sourceIdFromUri("src://mock-archive/item/KindOfBlue?format=flac")).toBe("mock-archive");
    expect(sourceIdFromUri("src://mock-qobuz/albums/abc123")).toBe("mock-qobuz");
    expect(sourceIdFromUri("src://mock-deezer/track/42")).toBe("mock-deezer");
    expect(sourceIdFromUri("src:///")).toBeNull();
    expect(sourceIdFromUri("src://")).toBeNull();
    expect(sourceIdFromUri("upnp://192.168.1.10:8200")).toBe("upnp://192.168.1.10:8200");
    expect(sourceIdFromUri("http://x/y")).toBeNull();
  });

  it("sourceBadge résout le nom et l'icône d'une source (#767)", () => {
    const sources = [
      mk("arc", "Internet Archive", true, "archive"),
      mk("dz", "Deezer · extraits 30 s", true, "deezer"),
      mk("pc", "Ma musique (PC)", true, "local"),
    ];
    expect(sourceBadge("arc", sources)).toEqual({ id: "arc", name: "Internet Archive", icon: "archive" });
    expect(sourceBadge("dz", sources)).toEqual({ id: "dz", name: "Deezer · extraits 30 s", icon: "deezer" });
    expect(sourceBadge("pc", sources)).toEqual({ id: "pc", name: "Ma musique (PC)", icon: "folder" });
    expect(sourceBadge("local", sources)).toEqual({ id: "local", name: "Dossier local", icon: "folder" });
    expect(sourceBadge("orphan", sources)).toEqual({ id: "orphan", name: "orphan", icon: "folder" });
    expect(sourceBadge(null, sources)).toBeNull();
    expect(sourceBadge("", sources)).toBeNull();
  });
  it("archiveItemId extrait l'identifiant d'un item archive.org (#150)", () => {
    expect(archiveItemId("src://arc/item/KindOfBlue")).toBe("KindOfBlue");
    expect(archiveItemId("src://arc/item/08-metallica-the-call-of-ktulu-instrumental/")).toBe("08-metallica-the-call-of-ktulu-instrumental");
    expect(archiveItemId("src://arc/item/My%20Item")).toBe("My Item");
    expect(archiveItemId("src://arc/file/KindOfBlue/01.mp3")).toBeNull();
    expect(archiveItemId("src://arc/popular")).toBeNull();
    expect(archiveItemId("upnp://h:8200")).toBeNull();
    // query ?format=… ignorée (#552)
    expect(archiveItemId("src://arc/item/KindOfBlue?format=flac")).toBe("KindOfBlue");
    expect(isArchiveItemUri("src://arc/item/KindOfBlue")).toBe(true);
    expect(isArchiveItemUri("src://arc/item/KindOfBlue?format=flac")).toBe(true);
    expect(isArchiveItemUri("src://arc/item/KindOfBlue/")).toBe(true); // slash final accepté
    expect(isArchiveItemUri("src://arc/file/KindOfBlue/01.flac")).toBe(false);
    expect(isArchiveItemUri("src://arc/popular")).toBe(false);
  });

});

describe("kindBlurb + sourceCardSub (#459 — sous-titre de carte source sans doublon)", () => {
  it("sourceCardSub rend le label du type quand le nom est distinct (NAS « musique » -> « SMB · CIFS »)", () => {
    expect(sourceCardSub({ name: "musique", kind: "smb" })).toBe("SMB · CIFS");
    expect(sourceCardSub({ name: "YouTube HS", kind: "youtube" })).toBe("YouTube (yt-dlp)");
  });

  it("rend la description du type quand le nom répète le label (insensible casse/ponctuation)", () => {
    expect(sourceCardSub({ name: "Internet Archive", kind: "archive" })).toBe("Catalogue gratuit d'archive.org");
    expect(sourceCardSub({ name: "  internet ARCHIVE ", kind: "archive" })).toBe("Catalogue gratuit d'archive.org");
    expect(sourceCardSub({ name: "Deezer · extraits 30 s", kind: "deezer" })).toBe("Extraits 30 s — API publique Deezer");
  });

  it("kindBlurb couvre tous les kinds connus et retombe sur le défaut", () => {
    const kinds = ["local", "usb", "smb", "upnp", "radio", "http", "qobuz", "tidal", "linein", "archive", "deezer", "spotifyprobe", "jamendo", "youtube"];
    for (const k of kinds) expect(kindBlurb(k).length).toBeGreaterThan(3);
    expect(kindBlurb("kind_inconnu")).toBe(kindLabel("kind_inconnu"));
  });
});

describe("groupRootEntries (#430 sections « Parcourir » façon Nova)", () => {
  const mk = (id: string, name: string, kind: string) => ({ id, name, enabled: true, kind });
  const upnp = (loc: string) => ({ friendly_name: "DS918+", location: loc, base_url: "", content_directory_control: "" });

  it("sépare « Ma musique » (local/usb/smb/upnp/linein) de « Streaming & radios »", () => {
    const sources = [mk("local", "Musique", "local"), mk("nas", "NAS", "smb"), mk("tidal", "Tidal", "tidal"), mk("radio", "FIP", "radio")];
    const entries = allSourcesEntries(sources, [upnp("upnp-one.test:8200")]);
    const g = groupRootEntries(entries, sources, [upnp("upnp-one.test:8200")]);
    expect(g.music.map((e) => e.name)).toEqual(["Musique", "NAS", "DS918+"]);
    expect(g.streaming.map((e) => e.name)).toEqual(["Tidal", "FIP"]);
  });

  it("classe tous les kinds cloud/streaming côté streaming", () => {
    const kinds = ["radio", "http", "qobuz", "tidal", "deezer", "spotifyprobe", "jamendo", "youtube", "archive"];
    const sources = kinds.map((k, i) => mk(`s${i}`, k, k));
    const g = groupRootEntries(allSourcesEntries(sources, []), sources, []);
    expect(g.streaming).toHaveLength(kinds.length);
    expect(g.music).toHaveLength(0);
  });

  it("retombe sur « Ma musique » pour un kind inconnu ou un UPnP", () => {
    const sources = [mk("x", "Bizarre", "kind_inconnu")];
    const devs = [upnp("upnp-two.test:8200")];
    const g = groupRootEntries(allSourcesEntries(sources, devs), sources, devs);
    expect(g.music.map((e) => e.uri)).toEqual(["src://x/", "upnp://upnp-two.test:8200"]);
    expect(g.streaming).toHaveLength(0);
  });
});

describe("isScannableKind (#463 scan réservé aux sources fichiers)", () => {
  it("accepte les kinds fichiers local/usb/smb/upnp", () => {
    for (const k of ["local", "usb", "smb", "upnp"]) expect(isScannableKind(k)).toBe(true);
  });
  it("exclut line-in et tous les kinds streaming", () => {
    for (const k of ["linein", "radio", "http", "qobuz", "tidal", "deezer", "spotifyprobe", "jamendo", "youtube", "archive", "inconnu", ""]) expect(isScannableKind(k)).toBe(false);
  });
});

describe("hasRemoteCovers (#510)", () => {
  it("vrai pour les sources avec cover_url distant (qobuz, jamendo, archive)", () => {
    expect(hasRemoteCovers("qobuz")).toBe(true);
    expect(hasRemoteCovers("jamendo")).toBe(true);
    expect(hasRemoteCovers("archive")).toBe(true);
  });

  it("faux pour les sources fichiers/locales (pas de pochette distante par entrée)", () => {
    expect(hasRemoteCovers("local")).toBe(false);
    expect(hasRemoteCovers("usb")).toBe(false);
    expect(hasRemoteCovers("smb")).toBe(false);
    expect(hasRemoteCovers("upnp")).toBe(false);
    expect(hasRemoteCovers("radio")).toBe(false);
    expect(hasRemoteCovers("")).toBe(false);
  });

  it("true for Deezer, Tidal and YouTube tracks (#1138), never asked for their folders", () => {
    for (const kind of ["deezer", "tidal", "youtube"]) {
      expect(hasRemoteCovers(kind)).toBe(true);
      expect(hasFolderCovers(kind)).toBe(false);
    }
    expect(hasFolderCovers("qobuz")).toBe(true);
    expect(hasFolderCovers("local")).toBe(true);
  });
});

describe("autoListView (#510)", () => {
  it("vue liste auto pour qobuz/jamendo (parité play.qobuz.com)", () => {
    expect(autoListView("qobuz")).toBe(true);
    expect(autoListView("jamendo")).toBe(true);
  });

  it("grille conservée pour les sources fichiers, archive et radios", () => {
    expect(autoListView("local")).toBe(false);
    expect(autoListView("usb")).toBe(false);
    expect(autoListView("smb")).toBe(false);
    expect(autoListView("archive")).toBe(false);
    expect(autoListView("radio")).toBe(false);
    expect(autoListView("")).toBe(false);
  });
});

describe("editorialRails (#83 rails éditoriaux de l'accueil)", () => {
  const qobuz = (over: Record<string, unknown> = {}) => ({ id: "qobuz1", name: "Qobuz", enabled: true, kind: "qobuz", ...over }) as never;

  it("rend une rail par section éditoriale (albums du moment, sélections, magazine) avec son uri browse", () => {
    const rails = editorialRails([qobuz()]);
    expect(rails.map((r) => r.rel)).toEqual(["discover/new-releases", "discover/editor-picks", "magazine/stories/editor-picks"]);
    expect(rails.map((r) => r.uri)).toEqual([
      "src://qobuz1/discover/new-releases/",
      "src://qobuz1/discover/editor-picks/",
      "src://qobuz1/magazine/stories/editor-picks/",
    ]);
    expect(rails.map((r) => r.label)).toEqual(["Albums du moment", "Sélections de la rédaction", "Magazine — À la une"]);
  });

  it("ignore les sources qobuz désactivées et les autres kinds", () => {
    expect(editorialRails([qobuz({ enabled: false }), { id: "nas", name: "NAS", enabled: true, kind: "smb" } as never])).toEqual([]);
  });

  it("rend les sections de chaque source qobuz active quand il y en a plusieurs", () => {
    const rails = editorialRails([qobuz(), qobuz({ id: "qobuz2", name: "Qobuz pro" })]);
    expect(rails).toHaveLength(6);
    expect(new Set(rails.map((r) => r.source.id))).toEqual(new Set(["qobuz1", "qobuz2"]));
  });
});

describe("albumFolderUri (#559)", () => {
  it("remonte au parent commun des dossiers de disques", () => {
    const uris = [
      "src://musique/1970/1971/Marvin Gaye - What's Going On/Deluxe Edition/01.flac",
      "src://musique/1970/1971/Marvin Gaye - What's Going On/Deluxe Edition, Disc 2/01.flac",
    ];
    expect(albumFolderUri(uris)).toBe("src://musique/1970/1971/Marvin Gaye - What's Going On");
  });
  it("retombe sur le dossier de la première piste si les sources diffèrent", () => {
    const uris = ["src://nas/a/01.flac", "src://usb/b/02.flac"];
    expect(albumFolderUri(uris)).toBe("src://nas/a");
  });
  it("dossier direct pour une piste unique", () => {
    expect(albumFolderUri(["src://nas/album/03.flac"])).toBe("src://nas/album");
  });
  it("null sans URI src://", () => {
    expect(albumFolderUri([])).toBeNull();
    expect(albumFolderUri(["http://example.com/x.mp3"])).toBeNull();
  });
});

describe("keepEditedFields (#739)", () => {
  const tidal = { id: "t", name: "Tidal", enabled: false, kind: "tidal", quality: "hires", token: "********", session_id: "********", api_base: "https://x" } as unknown as Source;
  it("garde les champs que le formulaire n'affiche pas, sans id, nom, état ni type", () => {
    expect(keepEditedFields(tidal, "tidal")).toEqual({ quality: "hires", token: "********", session_id: "********", api_base: "https://x" });
  });
  it("rien à garder pour un ajout ou un changement de type", () => {
    expect(keepEditedFields(null, "tidal")).toEqual({});
    expect(keepEditedFields(tidal, "qobuz")).toEqual({});
  });
});

describe("spotify (#737 — Spotify Connect dans Sources)", () => {
  const spotify = { id: "sp", name: "Spotify Connect", enabled: true, kind: "spotify" } as unknown as Source;

  it("icône, libellé et description du kind spotify", () => {
    expect(kindIconName("spotify")).toBe("spotify");
    expect(kindLabel("spotify")).toBe("Spotify Connect");
    expect(kindBlurb("spotify")).toBe("Auris apparaît comme enceinte dans l'app Spotify");
  });

  it("kind streaming, non scannable (pas de fichiers à indexer)", () => {
    expect(STREAMING_KINDS.has("spotify")).toBe(true);
    expect(isScannableKind("spotify")).toBe(false);
    expect(hasRemoteCovers("spotify")).toBe(false);
    expect(autoListView("spotify")).toBe(false);
  });

  it("sourceCardSub affiche la description quand le nom répète le libellé", () => {
    expect(sourceCardSub({ name: "Spotify Connect", kind: "spotify" })).toBe(kindBlurb("spotify"));
    expect(sourceCardSub({ name: "Salon", kind: "spotify" })).toBe("Spotify Connect");
  });

  it("groupRootEntries range une source spotify active côté « Streaming & radios »", () => {
    const entries = allSourcesEntries([spotify], []);
    expect(entries.map((e) => e.uri)).toEqual(["src://sp/"]);
    const { music, streaming } = groupRootEntries(entries, [spotify], []);
    expect(streaming.map((e) => e.uri)).toEqual(["src://sp/"]);
    expect(music).toHaveLength(0);
  });

  it("sourceBadge résout le nom et l'icône d'une source spotify", () => {
    expect(sourceBadge("sp", [spotify])).toEqual({ id: "sp", name: "Spotify Connect", icon: "spotify" });
  });
});

describe("spotifyprobe (#872 — sonde Spotify extraits 30 s)", () => {
  const probe = { id: "spp", name: "Spotify (30 s)", enabled: true, kind: "spotifyprobe" } as unknown as Source;

  it("icône, libellé et description du kind spotifyprobe", () => {
    expect(kindIconName("spotifyprobe")).toBe("spotify");
    expect(kindLabel("spotifyprobe")).toBe("Spotify (extraits 30 s)");
    expect(kindBlurb("spotifyprobe")).toBe("Extraits 30 s — pages publiques Spotify, sans compte");
  });

  it("kind streaming, non scannable (pas de fichiers à indexer)", () => {
    expect(STREAMING_KINDS.has("spotifyprobe")).toBe(true);
    expect(isScannableKind("spotifyprobe")).toBe(false);
    expect(hasRemoteCovers("spotifyprobe")).toBe(true);
    expect(autoListView("spotifyprobe")).toBe(false);
  });

  it("sourceCardSub affiche la description quand le nom répète le libellé", () => {
    expect(sourceCardSub({ name: "Spotify (extraits 30 s)", kind: "spotifyprobe" })).toBe(kindBlurb("spotifyprobe"));
    expect(sourceCardSub({ name: "Ma sonde Spotify", kind: "spotifyprobe" })).toBe("Spotify (extraits 30 s)");
  });

  it("groupRootEntries range une source spotifyprobe active côté « Streaming & radios »", () => {
    const entries = allSourcesEntries([probe], []);
    expect(entries.map((e) => e.uri)).toEqual(["src://spp/"]);
    const { music, streaming } = groupRootEntries(entries, [probe], []);
    expect(streaming.map((e) => e.uri)).toEqual(["src://spp/"]);
    expect(music).toHaveLength(0);
  });

  it("sourceBadge résout le nom et l'icône d'une source spotifyprobe", () => {
    expect(sourceBadge("spp", [probe])).toEqual({ id: "spp", name: "Spotify (30 s)", icon: "spotify" });
  });
});

describe("resolvedCopyLabel", () => {
  it("copie trouvée par la recherche (#833)", () => {
    expect(resolvedCopyLabel({ source_name: "Internet Archive", origin: "search" }))
      .toBe("Spotify → Internet Archive (copie trouvée)");
  });

  it("copie choisie par l'utilisateur (#833)", () => {
    expect(resolvedCopyLabel({ source_name: "YouTube", origin: "chosen" }))
      .toBe("Spotify → YouTube (copie choisie)");
  });

  it("names the service of the title (#1217)", () => {
    expect(resolvedCopyLabel({ source_name: "YouTube", origin: "search" }, "Deezer"))
      .toBe("Deezer → YouTube (copie trouvée)");
  });
});

describe("isDeezerExcerpt (#1217)", () => {
  it("is true for a Deezer title without a copy that plays 31 s or less of a longer one", () => {
    expect(isDeezerExcerpt("deezer", false, 30, 213)).toBe(true);
    expect(isDeezerExcerpt("deezer", false, 31, 36)).toBe(true);
  });

  it("is false when the whole title plays", () => {
    expect(isDeezerExcerpt("deezer", false, 213, 213)).toBe(false);
    expect(isDeezerExcerpt("deezer", false, 32, 213)).toBe(false);
    expect(isDeezerExcerpt("deezer", false, 30, 35)).toBe(false);
  });

  it("is false with a copy, for another source, or with a length still unknown", () => {
    expect(isDeezerExcerpt("deezer", true, 30, 213)).toBe(false);
    expect(isDeezerExcerpt("spotifyprobe", false, 30, 213)).toBe(false);
    expect(isDeezerExcerpt(undefined, false, 30, 213)).toBe(false);
    expect(isDeezerExcerpt("deezer", false, 0, 213)).toBe(false);
    expect(isDeezerExcerpt("deezer", false, undefined, 213)).toBe(false);
    expect(isDeezerExcerpt("deezer", false, 30, null)).toBe(false);
  });
});

describe("copyPageUrl (#870 — page web de la copie jouée d'un titre Spotify)", () => {
  it("YouTube : l'URI video/<id> devient l'URL watch", () => {
    expect(copyPageUrl("src://yt/video/dQw4w9WgXcQ", "youtube"))
      .toBe("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
    expect(copyPageUrl("src://yt/video/dQw4w9WgXcQ", undefined)).toBeNull();
    expect(copyPageUrl("src://yt/search/never+gonna", "youtube")).toBeNull();
  });

  it("archive.org : file/<item>/<fichier> et item/<item> deviennent la page de l'item", () => {
    expect(copyPageUrl("src://mock-archive/file/KindOfBlue/01 - So What.mp3", "archive"))
      .toBe("https://archive.org/details/KindOfBlue");
    expect(copyPageUrl("src://arc/item/KindOfBlue", "archive"))
      .toBe("https://archive.org/details/KindOfBlue");
    // identifiant percent-encodé dans l'URI : décodé puis ré-encodé pour l'URL
    expect(copyPageUrl("src://arc/file/My%20Item/01.mp3", "archive"))
      .toBe("https://archive.org/details/My%20Item");
    expect(copyPageUrl("src://arc/popular", "archive")).toBeNull();
  });

  it("Qobuz et Tidal : track/<id> devient la page publique du titre", () => {
    expect(copyPageUrl("src://q1/track/82425812", "qobuz"))
      .toBe("https://open.qobuz.com/track/82425812");
    expect(copyPageUrl("src://t1/track/150898918", "tidal"))
      .toBe("https://tidal.com/track/150898918");
    expect(copyPageUrl("src://t1/album/777", "tidal")).toBeNull();
  });

  it("null pour les kinds sans page publique ou les URI hors src://", () => {
    expect(copyPageUrl("src://local1/a.flac", "local")).toBeNull();
    expect(copyPageUrl("src://d1/track/12", "deezer")).toBeNull();
    expect(copyPageUrl("https://radio.example/stream", "radio")).toBeNull();
    expect(copyPageUrl("spotify:track:abc", "spotify")).toBeNull();
  });
});

describe("copyIconName (#870 — icône de marque de la source de la copie)", () => {
  it("YouTube a son icône de marque, les autres kinds leur icône de source", () => {
    expect(copyIconName("youtube")).toBe("youtube");
    expect(copyIconName("archive")).toBe("archive");
    expect(copyIconName("qobuz")).toBe("qobuz");
    expect(copyIconName("tidal")).toBe("tidal");
    expect(copyIconName("local")).toBe("folder");
    expect(copyIconName(undefined)).toBe("link");
  });
});

describe("showYoutubeTab (#875)", () => {
  it("hides the YouTube tab until yt-dlp is installed", () => {
    expect(showYoutubeTab(false, null)).toBe(false);
    expect(showYoutubeTab(false, "smb")).toBe(false);
    expect(showYoutubeTab(true, null)).toBe(true);
  });
  it("keeps it when editing a YouTube source", () => {
    expect(showYoutubeTab(false, "youtube")).toBe(true);
  });
});
