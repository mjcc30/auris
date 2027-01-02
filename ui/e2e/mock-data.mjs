// Données de démo du mock e2e : arborescence de navigation (BROWSE_MOCK) et
// résultats de recherche (SEARCH_*_MOCK, ARCHIVE_FILTER_MOCK) — extraits de
// mock-server.mjs (#833) pour respecter la limite de 500 lignes par fichier.
// BROWSE_MOCK est mutable (suppressions/ajouts simulés) : les importeurs
// partagent le même objet, resetBrowseMock() le restaure après un reset.

// #1135: tracks named as Qobuz names them, "N. Artist — Title (mm:ss)", with their tags.
const flac = { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 };
const qobuzTrack = (id, number, artist, title, album, secs) => ({
  name: `${number}. ${artist} — ${title} (${String(Math.floor(secs / 60)).padStart(2, "0")}:${String(secs % 60).padStart(2, "0")})`,
  uri: `src://mock-qobuz/track/${id}`, is_dir: false, size: null, format: flac, is_audio: true,
  meta: { title, artist, album, duration_secs: secs, track_number: number, year: null, external_url: null },
});
// #1138: a long Deezer list, to see that pictures are asked as they come on screen.
// #1209: no format, like the real server — it is not known before the title is opened.
const deezerTracks = Array.from({ length: 100 }, (_, i) => ({
  name: `Artist ${i % 7} — Song ${i + 1}`,
  uri: `src://mock-deezer/track/${i + 1}`, is_dir: false, size: null, format: null, is_audio: true,
  meta: { title: `Song ${i + 1}`, artist: `Artist ${i % 7}`, album: "", duration_secs: 30, track_number: null, year: null, external_url: null },
}));

export const BROWSE_MOCK = {
  "src://mock-qobuz/discover/best-sellers/": [
    { name: "Thriller (Remaster) — Michael Jackson", uri: "src://mock-qobuz/album/b0cksdkfprljb", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Grands voyages — Qobuz", uri: "src://mock-qobuz/playlist/900003", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/album/b0cksdkfprljb": [
    qobuzTrack(31, 1, "Michael Jackson", "Wanna Be Startin' Somethin'", "Thriller (Remaster)", 362),
    qobuzTrack(32, 2, "Michael Jackson", "Baby Be Mine", "Thriller (Remaster)", 260),
    qobuzTrack(33, 3, "Michael Jackson", "P.Y.T. (Pretty Young Thing) (Démo originale inédite, version longue)", "Thriller (Remaster)", 238),
  ],
  "src://mock-qobuz/playlist/900003": [
    qobuzTrack(41, 1, "Melanie De Biasio", "Your Freedom Is the End of Me", "Blackened Cities", 230),
    qobuzTrack(42, 2, "Rhiannon Giddens & Francesco Turrisi", "Avalon", "They're Calling Me Home", 256),
    qobuzTrack(43, 3, "Led Zeppelin", "Whole Lotta Love (Remaster)", "Led Zeppelin II", 334),
  ],
  "src://mock-deezer/": [
    { name: "Top titres — Deezer", uri: "src://mock-deezer/playlist/100", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Top albums", uri: "src://mock-deezer/albums", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-deezer/playlist/100": deezerTracks,
  "src://mock-local/": [
    { name: "musique", uri: "src://mock-local/musique/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Morceau Un.flac", uri: "src://mock-local/morceau-un.flac", is_dir: false, size: 4200000, format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, is_audio: true },
  ],
  "src://mock-local/musique/": [
    { name: "Morceau Deux.flac", uri: "src://mock-local/musique/morceau-deux.flac", is_dir: false, size: 5100000, format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 }, is_audio: true },
    // #152 : archive .zip = dossier virtuel
    { name: "album.zip", uri: "src://mock-local/musique/album.zip", is_dir: true, size: 12345678, format: null, is_audio: false },
  ],
  "src://mock-local/musique/album.zip": [
    { name: "CD2", uri: "src://mock-local/musique/album.zip/CD2", is_dir: true, size: null, format: null, is_audio: false },
    { name: "01 - Song.dsf", uri: "src://mock-local/musique/album.zip/01 - Song.dsf", is_dir: false, size: 9800000, format: { kind: "dsf", sample_rate: 2822400, bits: 1, channels: 2 }, is_audio: true },
    { name: "02 - Song.flac", uri: "src://mock-local/musique/album.zip/02 - Song.flac", is_dir: false, size: 42000000, format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 }, is_audio: true },
  ],
  "src://mock-local/musique/album.zip/CD2": [
    { name: "03 - Live.dsf", uri: "src://mock-local/musique/album.zip/CD2/03 - Live.dsf", is_dir: false, size: 8800000, format: { kind: "dsf", sample_rate: 2822400, bits: 1, channels: 2 }, is_audio: true },
  ],
  "src://mock-nas/": [
    { name: "flac", uri: "src://mock-nas/flac/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  // #463 : une webradio a un « dossier » racine (le flux), mais rien à scanner
  "src://mock-radio/": [
    { name: "Flux FIP.mp3", uri: "src://mock-radio/flux-fip.mp3", is_dir: false, size: null, format: null, is_audio: true },
  ],
  // #186 : source externe « archive » avec un dossier album navigable
  "src://mock-archive/": [
    { name: "Metallica - Ride The Lightning (Album) (1984) [FLAC]", uri: "src://mock-archive/Metallica - Ride The Lightning (Album) (1984) [FLAC]", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-archive/Metallica - Ride The Lightning (Album) (1984) [FLAC]": [
    { name: "01 - Fight Fire With Fire.flac", uri: "src://mock-archive/Metallica - Ride The Lightning (Album) (1984) [FLAC]/01 - Fight Fire With Fire.flac", is_dir: false, size: 9800000, format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 }, is_audio: true },
  ],
  // #552 : item archive.org (source kind "archive") avec fichiers de formats mixtes
  "src://mock-arch2/": [
    { name: "KindOfBlue", uri: "src://mock-arch2/item/KindOfBlue", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-arch2/item/KindOfBlue": [
    { name: "01 - So What.flac", uri: "src://mock-arch2/file/KindOfBlue/01 - So What.flac", is_dir: false, size: 42000000, format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, is_audio: true },
    { name: "02 - Freddie Freeloader.flac", uri: "src://mock-arch2/file/KindOfBlue/02 - Freddie Freeloader.flac", is_dir: false, size: 61000000, format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 }, is_audio: true },
    { name: "01 - So What.mp3", uri: "src://mock-arch2/file/KindOfBlue/01 - So What.mp3", is_dir: false, size: 8100000, format: { kind: "mp3", sample_rate: 44100, bits: 16, channels: 2 }, is_audio: true },
    { name: "03 - Blue In Green.dsf", uri: "src://mock-arch2/file/KindOfBlue/03 - Blue In Green.dsf", is_dir: false, size: 88000000, format: { kind: "dsf", sample_rate: 2822400, bits: 1, channels: 2 }, is_audio: true },
  ],
  // #510 : arborescence Qobuz façon play.qobuz.com (Découvrir / Magazine / Favoris / Mes playlists)
  "src://mock-qobuz/": [
    { name: "Découvrir", uri: "src://mock-qobuz/discover/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Magazine", uri: "src://mock-qobuz/magazine/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Favoris", uri: "src://mock-qobuz/favorites/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Mes playlists", uri: "src://mock-qobuz/playlists/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/discover/": [
    { name: "Nouveautés", uri: "src://mock-qobuz/discover/new-releases/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Meilleures ventes", uri: "src://mock-qobuz/discover/best-sellers/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Les plus écoutés", uri: "src://mock-qobuz/discover/most-streamed/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Sorties suivies", uri: "src://mock-qobuz/discover/followed-releases/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Playlists Qobuz", uri: "src://mock-qobuz/discover/playlists/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Tags", uri: "src://mock-qobuz/discover/tags/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/discover/new-releases/": [
    { name: "Dune (Live) — Hans Zimmer", uri: "src://mock-qobuz/album/abc123/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "The Meeting — AMG", uri: "src://mock-qobuz/album/xyz789/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/discover/followed-releases/": [
    { name: "Beat'em All — SHIBUYA!", uri: "src://mock-qobuz/album/be1/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/discover/playlists/": [
    { name: "Sélection de la rédaction — Qobuz", uri: "src://mock-qobuz/playlist/900001/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/discover/tags/": [
    { name: "Best of", uri: "src://mock-qobuz/discover/tag/best-of/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/discover/tag/best-of/": [
    { name: "Best of 2026 — Qobuz", uri: "src://mock-qobuz/playlist/900002/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/magazine/": [
    { name: "Stories", uri: "src://mock-qobuz/magazine/stories/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Distinctions de la presse", uri: "src://mock-qobuz/magazine/awards/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/magazine/stories/": [
    { name: "À la une", uri: "src://mock-qobuz/magazine/stories/editor-picks/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Actualités", uri: "src://mock-qobuz/magazine/stories/news/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Interviews", uri: "src://mock-qobuz/magazine/stories/interviews/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/magazine/stories/news/": [
    { name: "Qobuzissime : AMG — « The Meeting »", uri: "src://mock-qobuz/story/ABC123", is_dir: false, size: null, format: null, is_audio: false },
  ],
  // #83 : rails éditoriaux de l'accueil (sélections de la rédaction, magazine à la une)
  "src://mock-qobuz/discover/editor-picks/": [
    { name: "The Meeting — AMG", uri: "src://mock-qobuz/album/xyz789/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Dune (Live) — Hans Zimmer", uri: "src://mock-qobuz/album/abc123/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/magazine/stories/editor-picks/": [
    { name: "Qobuzissime : AMG — « The Meeting »", uri: "src://mock-qobuz/story/EDITO1", is_dir: false, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/magazine/awards/": [
    { name: "Qobuzissime", uri: "src://mock-qobuz/award/aw1/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/award/aw1/": [
    { name: "The Meeting — AMG", uri: "src://mock-qobuz/album/xyz789/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/favorites/": [
    { name: "Albums", uri: "src://mock-qobuz/favorites/albums/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Artistes", uri: "src://mock-qobuz/favorites/artists/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Pistes", uri: "src://mock-qobuz/favorites/tracks/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Playlists", uri: "src://mock-qobuz/favorites/playlists/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Labels", uri: "src://mock-qobuz/favorites/labels/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Récompenses", uri: "src://mock-qobuz/favorites/awards/", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Articles", uri: "src://mock-qobuz/favorites/articles/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/favorites/albums/": [
    { name: "The Meeting — AMG", uri: "src://mock-qobuz/album/xyz789/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/favorites/labels/": [
    { name: "Nonesuch", uri: "src://mock-qobuz/label/5/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/label/5/": [
    { name: "At the Purchaser's Option — Rhiannon Giddens", uri: "src://mock-qobuz/album/pu1/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/favorites/articles/": [
    { name: "Qobuzissime : AMG — « The Meeting »", uri: "src://mock-qobuz/story/ABC123", is_dir: false, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/playlists/": [
    { name: "An Introduction to Qobuz", uri: "src://mock-qobuz/playlist/504746/", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-qobuz/playlist/504746/": [
    { name: "1. Melanie De Biasio — Your Freedom Is the End of Me (03:50)", uri: "src://mock-qobuz/track/11", is_dir: false, size: null, format: { kind: "flac", sample_rate: 48000, bits: 24, channels: 2 }, is_audio: true },
    { name: "2. Rhiannon Giddens — At the Purchaser's Option (04:16)", uri: "src://mock-qobuz/track/12", is_dir: false, size: null, format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, is_audio: true },
    { name: "3. Led Zeppelin — Whole Lotta Love (Remaster) (05:34)", uri: "src://mock-qobuz/track/13", is_dir: false, size: null, format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 }, is_audio: true },
  ],
  "src://mock-qobuz/album/abc123/": [
    { name: "1. Hans Zimmer — Main Title (03:12)", uri: "src://mock-qobuz/track/21", is_dir: false, size: null, format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 }, is_audio: true },
    { name: "2. Hans Zimmer — The Duloc Battle (04:01)", uri: "src://mock-qobuz/track/22", is_dir: false, size: null, format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 }, is_audio: true },
  ],
  // #290 + #514 : source Tidal — arborescence façon web player (Accueil / Explorer / Ma collection)
  "src://mock-tidal/": [
    { name: "Accueil", uri: "src://mock-tidal/home", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Explorer", uri: "src://mock-tidal/explorer", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Ma collection", uri: "src://mock-tidal/collection", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/home": [
    { name: "Activité", uri: "src://mock-tidal/home/activity", is_dir: true, size: null, format: null, is_audio: false },
    { name: "1. ArtA — Song A (03:20)", uri: "src://mock-tidal/track/501", is_dir: false, size: null, format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, is_audio: true },
    { name: "Album A — ArtA", uri: "src://mock-tidal/album/601", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Mix du vendredi", uri: "src://mock-tidal/playlist/uuid-1", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/home/activity": [
    { name: "A very chilly christmas — Chilly Gonzales", uri: "src://mock-tidal/album/161451880", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/explorer": [
    { name: "Explorer", uri: "src://mock-tidal/explorer/explore", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Nouveautés", uri: "src://mock-tidal/explorer/new", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Top", uri: "src://mock-tidal/explorer/top", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Vidéos recommandées", uri: "src://mock-tidal/explorer/videos", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Toutes les vidéos", uri: "src://mock-tidal/explorer/allvideos", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Mix", uri: "src://mock-tidal/explorer/mixpage", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Hi-Res", uri: "src://mock-tidal/explorer/hires", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/explorer/top": [
    { name: "1. ArtA — Song A (03:20)", uri: "src://mock-tidal/track/501", is_dir: false, size: null, format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, is_audio: true },
    { name: "2. ArtB — Song B (03:00)", uri: "src://mock-tidal/track/502", is_dir: false, size: null, format: { kind: "flac", sample_rate: 192000, bits: 24, channels: 2 }, is_audio: true },
    { name: "Album A — ArtA", uri: "src://mock-tidal/album/601", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Artiste H", uri: "src://mock-tidal/artist/701", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Mix du vendredi", uri: "src://mock-tidal/playlist/uuid-1", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/explorer/videos": [
    { name: "Clip A", uri: "src://mock-tidal/video/801", is_dir: false, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/collection": [
    { name: "Albums", uri: "src://mock-tidal/collection/albums", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Artistes", uri: "src://mock-tidal/collection/artists", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Pistes", uri: "src://mock-tidal/collection/tracks", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Vidéos", uri: "src://mock-tidal/collection/videos", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Mixes", uri: "src://mock-tidal/collection/mixes", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Playlists", uri: "src://mock-tidal/collection/playlists", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/collection/videos": [
    { name: "Clip A", uri: "src://mock-tidal/video/801", is_dir: false, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/collection/mixes": [
    { name: "Daily Mix 1", uri: "src://mock-tidal/mix/mx1", is_dir: false, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/collection/playlists": [
    { name: "Mix du vendredi", uri: "src://mock-tidal/playlist/uuid-1", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Dossier 9", uri: "src://mock-tidal/collection/playlists/folder/f9", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/collection/playlists/folder/f9": [
    { name: "Playlist publique", uri: "src://mock-tidal/playlist/uuid-2", is_dir: true, size: null, format: null, is_audio: false },
  ],
  // legacy aliases (#290): the old root paths still resolve
  "src://mock-tidal/top": [
    { name: "1. ArtA — Song A (03:20)", uri: "src://mock-tidal/track/501", is_dir: false, size: null, format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, is_audio: true },
  ],
  "src://mock-tidal/videos": [
    { name: "Clip A", uri: "src://mock-tidal/video/801", is_dir: false, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/favorites": [
    { name: "Albums", uri: "src://mock-tidal/favorites/albums", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Pistes", uri: "src://mock-tidal/favorites/tracks", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Artistes", uri: "src://mock-tidal/favorites/artists", is_dir: true, size: null, format: null, is_audio: false },
    { name: "Vidéos", uri: "src://mock-tidal/favorites/videos", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/favorites/tracks": [
    { name: "1. ArtA — Song A (03:20)", uri: "src://mock-tidal/track/501", is_dir: false, size: null, format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, is_audio: true },
  ],
  "src://mock-tidal/playlists": [
    { name: "Mix du vendredi", uri: "src://mock-tidal/playlist/uuid-1", is_dir: true, size: null, format: null, is_audio: false },
  ],
  "src://mock-tidal/playlist/uuid-1": [
    { name: "1. ArtA — Song A (03:20)", uri: "src://mock-tidal/track/501", is_dir: false, size: null, format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, is_audio: true },
  ],
  "src://mock-tidal/album/601": [
    { name: "1. ArtA — Song A (03:20)", uri: "src://mock-tidal/track/501", is_dir: false, size: null, format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, is_audio: true },

  ],
  // #872 : sonde Spotify (extraits 30 s via pages embed) — racine d'aide puis
  // l'arbre d'un lien résolu (pistes jouables, format « codec » mp3, pochettes
  // distantes servies par /api/browse/cover).
  "src://mock-sp/": [
    { name: "Collez un lien Spotify (piste, album, playlist ou artiste) dans la Recherche, puis cliquez « Écouter les extraits 30 s » pour le parcourir ici — extraits 30 s, sans compte (#872). Limite : 10 titres par artiste.", uri: "src://mock-sp/", is_dir: false, size: null, format: null, is_audio: false },
  ],
  "src://mock-sp/playlist/37i9dQZF1DXcBWIGoYBM5M": [
    { name: "Rick Astley — Never Gonna Give You Up", uri: "src://mock-sp/track/4cOdK2wGLETKBW3PvgPWqT", is_dir: false, size: null, format: { kind: "codec", codec: "mp3" }, is_audio: true, meta: { title: "Never Gonna Give You Up", artist: "Rick Astley", album: "", duration_secs: 213, track_number: null, year: 1987, external_url: "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT" } },
    { name: "Don Toliver — VOGUE", uri: "src://mock-sp/track/0VgkAe9h3vNRT4Uy8v5J7x", is_dir: false, size: null, format: { kind: "codec", codec: "mp3" }, is_audio: true, meta: { title: "VOGUE", artist: "Don Toliver", album: "", duration_secs: 187, track_number: null, year: null, external_url: "https://open.spotify.com/track/0VgkAe9h3vNRT4Uy8v5J7x" } },
  ],
};

// #208 : restauration du listing après une suppression (reset)
const BROWSE_MOCK_INIT = JSON.parse(JSON.stringify(BROWSE_MOCK));
export function resetBrowseMock() {
  for (const k of Object.keys(BROWSE_MOCK)) delete BROWSE_MOCK[k];
  Object.assign(BROWSE_MOCK, JSON.parse(JSON.stringify(BROWSE_MOCK_INIT)));
}

// #477 : résultats de recherche « bibliothèque » (titres/albums/artistes/playlists/radios)
// filtrés par q comme le backend, pour tester chips/tri/filtres de la page Recherche v2.
// Les pistes ont source_id "local" : le filtre ?source= les exclut sauf pour "local".
export const SEARCH_TRACKS_MOCK = [
  { id: "s1", title: "Nothing Else Matters", artist: "Metallica", album: "Metallica (Black Album)", album_artist: "Metallica", duration_secs: 367, track_number: 3, disc_number: 1, year: 1991, genre: "Metal", uri: "auris://local/s1", source_id: "local", format: { kind: "flac", sample_rate: 44100, bits: 24, channels: 2 }, size_bytes: null, has_cover: false },
  { id: "s2", title: "Enter Sandman", artist: "Metallica", album: "Metallica (Black Album)", album_artist: "Metallica", duration_secs: 332, track_number: 1, disc_number: 1, year: 1991, genre: "Metal", uri: "auris://local/s2", source_id: "local", format: { kind: "mp3", sample_rate: 44100, bits: 16, channels: 2 }, size_bytes: null, has_cover: false },
];
export const SEARCH_ALBUMS_MOCK = [
  { id: "sa1", title: "Ride The Lightning", artist: "Metallica", year: 1984, cover_track_id: "s2", track_count: 8, duration_secs: 2600 },
  { id: "sa2", title: "Master of Puppets", artist: "Metallica", year: 1986, cover_track_id: "s1", track_count: 9, duration_secs: 2900 },
];
export const SEARCH_ARTISTS_MOCK = [
  { id: "sar1", name: "Metallica", album_count: 8 },
  { id: "sar2", name: "Metallica Tribute Band", album_count: 1 },
];
export const SEARCH_PLAYLISTS_MOCK = [
  { id: "spl1", name: "Metallica live 1991", track_ids: ["s1", "s2"], created_at: 1_700_000_000 },
];
export const SEARCH_RADIOS_MOCK = [
  { id: "sr1", name: "Metallica Radio", url: "http://stream.example/metallica", origin: "builtin" },
];

// #186 : résultats de recherche « Sources externes » (filtrés par q et source comme le backend)
export const SEARCH_SOURCES_MOCK = [
  { name: "Metallica - Ride The Lightning (Album) (1984) [FLAC] — Metallica", uri: "src://mock-archive/Metallica - Ride The Lightning (Album) (1984) [FLAC]", is_dir: true, size: null, format: null, is_audio: false },
  { name: "Ride The Lightning — Metallica (Qobuz)", uri: "src://mock-qobuz/albums/abc123", is_dir: true, size: null, format: null, is_audio: false },
  // #290 : entrée « Tidal » dans les résultats de recherche « Sources externes »
  { name: "Top — Tidal", uri: "src://mock-tidal/top", is_dir: true, size: null, format: null, is_audio: false },
  // #833 : résultat Deezer avec meta (artiste/album/durée), sans format comme le
  // vrai serveur (#1209 : il n'est pas connu avant d'ouvrir le titre).
  { name: "Never Gonna Give You Up — Rick Astley (Deezer)", uri: "src://mock-deezer/track/3135556", is_dir: false, size: null, format: null, is_audio: true, meta: { title: "Never Gonna Give You Up", artist: "Rick Astley", album: "Whenever You Need Somebody", duration_secs: 213, track_number: null, year: null, external_url: "https://www.deezer.com/track/3135556" } },
];

// #755 : items archive.org avec année, collection, créateur et formats (filtres de recherche).
export const ARCHIVE_FILTER_MOCK = [
  { name: "Metallica - Ride The Lightning (Album) (1984) [FLAC] — Metallica", year: 1984, collection: "audio_music", creator: "Metallica", formats: ["flac"], downloads: 2000, uri: "Metallica - Ride The Lightning (Album) (1984) [FLAC]" },
  { name: "Grateful Dead Live at Winterland — Grateful Dead (1974 · etree)", year: 1974, collection: "etree", creator: "Grateful Dead", formats: ["flac", "mp3"], downloads: 900, id: "gd74" },
  { name: "Kind of Blue — Miles Davis (1959 · hifidelity)", year: 1959, collection: "hifidelity", creator: "Miles Davis", formats: ["flac"], downloads: 500, id: "kob" },
  { name: "Early Blues 78s — Various (1928 · 78rpm)", year: 1928, collection: "78rpm", creator: "Various", formats: ["mp3"], downloads: 100, id: "blues78" },
];

// #1059: a library of many artists and albums, to count the pictures a list asks.
// Near the end, one entry has no embedded cover and one has no picture at all.
const paddedNumber = (i) => String(i).padStart(4, "0");
const bigCover = (i) => (i === 700 ? null : i === 701 ? "nocover" : `big-${i}`);
const bigId = (i) => (i === 701 ? "noimage" : `big-${i}`);
export const bigLibrary = ({ artists, albums }) => ({
  artists: Array.from({ length: artists }, (_, i) => ({ id: bigId(i), name: `Artist ${paddedNumber(i)}`, album_count: 1, cover_track_id: bigCover(i) })),
  albums: Array.from({ length: albums }, (_, i) => ({ id: bigId(i), title: `Album ${paddedNumber(i)}`, artist: `Artist ${paddedNumber(i % artists)}`, year: null, cover_track_id: bigCover(i), track_count: 1, duration_secs: 60 })),
});
