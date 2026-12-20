# NUCLEAR_FEATURES_AUDIT.md — 12 fonctionnalités de Nuclear face à Auris (2026-12-20, base 500efcb)

Rapport en lecture seule, mode Ponytail FULL (ton et échelle : [PONYTAIL_AUDIT.md](PONYTAIL_AUDIT.md)).
Source lue : `nukeop/nuclear` au commit `b5aea35` (2026-12-13, player 1.59.0),
clone `--depth 1` jetable, sans `packages/storybook`, `packages/website`,
`packages/docs` ni `__snapshots__`. Les comptes de lignes excluent les tests.
Aucun code d'Auris n'a été modifié ; chaque portage proposé part sur sa propre
branche, en TDD, après revendication de l'issue (AGENTS.md, « Coordination »).

**Ce que fait Nuclear :** un lecteur de bureau Tauri (Rust mince + React épais)
qui ne possède aucune musique : des plugins JavaScript fournissent métadonnées
et flux (YouTube via yt-dlp surtout), lus par un `<audio>`/MSE dans la webview.
L'état (file, favoris, playlists, réglages) vit dans des stores zustand côté
React, persistés en JSON par `tauri-plugin-store`.

**Ce que fait Auris :** un serveur Rust qui possède l'état (engine, bibliothèque
sled, sources) et joue bit-perfect sur un DAC ; l'UI React n'est qu'un client
REST/WebSocket parmi d'autres (Subsonic, MPD, Volumio).

**Conséquence qui traverse tout l'audit :** chez Nuclear, tout ce qui part du
Rust (MCP, MPD, HTTP API, contrôles média) doit traverser un pont
Rust → évènement Tauri → React → store, puis revenir. Chez Auris l'état est déjà
en Rust : chaque portage se branche directement sur l'engine ou la
bibliothèque. Aucun pont n'est à copier.

**Cartes projections citées** (`projections show -p <id> --trust`, arbre de
travail = 500efcb) : `auris-cargo-workspace` (8 crates, `auris-web` est le seul
à dépendre de `auris-plugins`/`auris-updater` hors binaire),
`auris-api-surface` (474 routes et exports TS), `auris-sources` (14
`SourceKind`, 6 modules partagés). Aucun portage ci-dessous n'ajoute de
dépendance externe ni d'arête entre crates.

**Fichiers d'Auris déjà au-dessus de 500 lignes que les portages touchent**
(règle 4 : découpe par responsabilité dans un commit `refactor/` d'abord) :
`crates/auris-web/src/lib.rs` (2530), `crates/auris-player/src/engine.rs`
(2333), `crates/auris-library/src/lib.rs` (1685), `crates/auris-core/src/settings.rs`
(1376), `crates/auris-core/src/model.rs` (959), `crates/auris-web/src/subsonic.rs`
(640), `ui/src/App.tsx` (806). Les plans évitent de les grossir : nouveau module
à côté, une ligne de branchement au plus.

---

## 1. Recherche et flux multi-sources

### (a) Comment Nuclear le code

- `packages/player/src/services/streamResolution/` (≈ 310 lignes) :
  `ItemStreamResolver` demande au plugin de streaming actif une liste de
  `StreamCandidate` (`searchForTrackV2`), essaie le premier non échoué, retire
  ceux qui échouent et passe au suivant ; `streamPrefetcher.ts` résout d'avance
  les N pistes suivantes (`core.playback.streamPrefetchCount`).
- `services/streamingHost.ts` : retry exponentiel (500 ms × 2ⁿ),
  `isStreamExpired()` compare `lastResolvedAtIso` à `playback.streamExpiryMs`.
- `services/streamVerification.ts` + `apis/streamVerificationApi.ts` : un
  **service distant de Nuclear** vote pour « le bon flux » d'une piste (score,
  `weaklyVerified` sous 3 votes) ; écriture locale + POST distant.
- `audioSource.ts` encode l'URL du flux en base64 et la fait passer par
  `src-tauri/src/stream_server.rs` (205 lignes, axum sur 127.0.0.1:9100-9109,
  `Access-Control-Allow-Origin: *`) pour contourner CORS ; lecture par
  `packages/hifi` (2078 lignes, MSE/fMP4 maison).
- `src-tauri/src/ytdlp*.rs` (≈ 1200 lignes avec setup et vérification GPG).
- Total ≈ 2200 lignes hors `hifi`.

### (b) Verdict Ponytail

- **Piège confirmé : l'URL de flux est stockée dans la file.** `resolve()`
  écrit `streamCandidates` (dont `stream.url`) dans l'item, et
  `stores/queue/persistence.ts` sauvegarde `queue.items` tel quel dans
  `queue.json`. D'où la rustine `streamExpiryMs` + `resolveWithFreshStreams()`
  + `stripResolutionState()` : trois mécanismes pour réparer une donnée qui
  n'aurait jamais dû être persistée.
- **Proxy local ouvert** : `stream_server.rs` relaie n'importe quelle URL
  http(s) encodée, sans jeton, avec CORS `*` : toute page web visitée peut
  l'utiliser comme relais vers le LAN tant que Nuclear tourne. Il n'existe que
  parce que la lecture se fait dans la webview.
- **Service de vérification distant** : envoie au serveur de Nuclear chaque
  piste écoutée (artiste/titre) dès que l'option est active. Utile pour
  YouTube (mauvaises versions), YAGNI pour Auris, qui joue d'abord des
  fichiers et des catalogues identifiés (Qobuz, Tidal, Deezer).
- `packages/hifi` : un lecteur MSE maison de 2000 lignes, sans objet chez Auris
  (symphonia/ffmpeg côté serveur, chemin bit-perfect).

### (c) Plan de portage minimal pour Auris

**Déjà présent (ne pas refaire)** : recherche fédérée
`SourcesManager::search_sources_filtered` (`auris-sources/src/manager/mod.rs:311`,
carte `auris-sources`) ; résolution **paresseuse** par URI à la lecture
(`open_uri`, `open_uri_prefetch`, ligne 371-380) — la file ne contient que des
URI (`qobuz…`, `youtube…`, `spotify:track:<id>`), jamais une URL signée, donc le
piège de Nuclear n'existe pas ; préchargement (`open_uri_prefetch`) ; cache
`spotify:track:<id>` → URI jouable effacé sur échec (`manager/mod.rs:386`).

**À porter, une seule idée :** la **liste de candidats** de repli.
Aujourd'hui un `spotify:track:<id>` se résout vers une seule URI ; si elle
échoue, la piste échoue.

- Crate : `auris-sources` (`spotify_match.rs`, `manager/mod.rs`).
- Donnée : `spotify_cache: HashMap<String, Vec<String>>` (candidats triés par
  score de `spotify_match`) au lieu de `HashMap<String, String>` ; sur erreur
  d'`open_uri`, on retire la tête et on essaie la suivante (au plus 3).
- Aucun nouvel arbre sled, aucune route, aucun message WS.
- ≈ 30 lignes + tests.
- **Dépendance** : `spotify_match.rs`/`spotify_link.rs` sont dans le périmètre de
  #832 (`status/in-progress`) : ne pas toucher avant la fusion de #832 (WIP = 1).
- **Chemin bit-perfect** : inchangé, le repli choisit seulement l'URI ouverte ;
  le décodeur et `render_samples` ne voient rien.
- Rejeté : service de vérification communautaire, proxy CORS, lecteur MSE.

---

## 2. Pages artiste (bio, discographie, similaires)

### (a) Comment Nuclear le code

- `player/src/views/Artist/` (788 lignes) : 5 hooks react-query
  (`useArtistBio`, `useArtistAlbums`, `useArtistRelatedArtists`,
  `useArtistPlaylists`, `useArtistSocialStats`), chacun appelant un
  **fournisseur de métadonnées** (plugin) via `services/metadataHost.ts` ;
  composants `ArtistBioHeader`, `ArtistAlbumsGrid`, `ArtistPopularTracks`,
  `ArtistSimilarArtists`, `ArtistSocialHeader`, chacun avec son squelette.
- Aucune donnée en propre : sans plugin de métadonnées, page vide.

### (b) Verdict Ponytail

- Architecture saine pour un lecteur sans bibliothèque, mais tout le contenu
  dépend d'un plugin tiers (Last.fm, Discogs…) : la page ne vaut que ce que
  vaut le plugin installé.
- Un squelette par bloc (×5) : coût UI réel pour un gain perçu faible.

### (c) Plan de portage minimal pour Auris

**Déjà présent** : `GET /api/library/artist_info/{artist_id}`
(`auris-web/src/artistinfo.rs`, carte `auris-api-surface`) : bio + image
Wikipedia (cache sled `bios`), discographie MusicBrainz + pochettes CAA,
artistes similaires par tag dominant, galerie ; affiché dans
`ui/src/views/Library.tsx:303-380`. Nuclear n'apporte rien de plus sur ces
trois points.

**À porter : « Titres populaires » à partir de l'écoute locale** (Nuclear les
prend chez un fournisseur ; Auris a déjà l'historique).

- Crate : `auris-library` (nouveau module `top.rs`, la `lib.rs` étant à 1685
  lignes) : `pub fn artist_top_tracks(&self, artist_key: &str, n: usize) -> Vec<(Track, u32)>`
  qui compte l'arbre `history` (`TREE_HISTORY`) par `track_id` filtré sur
  `artist_key`.
- Route : champ `top_tracks` ajouté à la réponse existante
  `artist_info` (aucune route nouvelle) ; UI : une `TrackTable` de 5 lignes
  dans `Library.tsx`.
- ≈ 25 lignes Rust + 10 lignes UI + tests. Zéro dépendance.
- Rejeté : statistiques sociales (abonnés, auditeurs) — ni source fiable sans
  compte, ni usage dans un foyer.

---

## 3. Pages album et listes de pistes

### (a) Comment Nuclear le code

- `player/src/views/Album/` (206 lignes) : `AlbumHeader` + `AlbumTrackList`,
  données du fournisseur de métadonnées ; `packages/ui/src/components/TrackTable`
  virtualisé (`@tanstack/react-table` + `@tanstack/react-virtual`).

### (b) Verdict Ponytail

- Vue mince et propre. Le poids est dans la table générique
  (react-table + react-virtual) : justifiable pour des listes de 10 000
  pistes, pas pour un album de 12.

### (c) Plan de portage minimal pour Auris

**Déjà présent** : `GET /api/library/albums/{id}`, `TrackTable.tsx`, vue album de
`Library.tsx`, export zip `GET /api/library/albums/{id}/export`.

**Rien à porter.** La seule vue album manquante, celle d'un album Spotify
complet (pochette, artiste, toutes les pistes), est exactement le sujet de
#832 (en cours, autre agent) : ne pas la dupliquer ici.

---

## 4. File d'attente (shuffle sans répétition, repeat, virtualisation, glisser-déposer)

### (a) Comment Nuclear le code

- `player/src/stores/queue/` + `packages/ui/src/components/QueuePanel` +
  `QueueItem` : ≈ 1600 lignes.
- `stores/queue/playOrder.ts` (144 lignes) : classe immuable `PlayOrder`
  (`itemIds`, `cursor`, `playNextTailId`) : `shuffle()` = la piste courante en
  tête puis une **permutation** (lodash `shuffle`) du reste ; `shuffleIn()`
  mélange les ajouts sans toucher au passé ni au bloc « lire ensuite » ;
  `playNext()`, `remove()`. Repeat (`off/all/one`) dans `actions/navigation.ts`.
- `stores/queue/persistence.ts` : `queue.items`, `currentIndex`, `playOrder`,
  `playCursor` dans `queue.json`, réécrit **à chaque action** (promesses
  chaînées), état `loading/error` remis à `idle` au chargement.
- Glisser-déposer : `@dnd-kit/core` + `@dnd-kit/sortable` +
  `@dnd-kit/utilities` (`useQueueDrag.ts`, `QueueReorderLayer.tsx`).
- Virtualisation : `@tanstack/react-virtual` (`useVirtualRows.ts`).

### (b) Verdict Ponytail

- `PlayOrder` est **la bonne idée** : une permutation garantit que chaque piste
  passe une fois avant toute répétition. C'est 40 lignes utiles.
- Persistance à chaque clic : écriture disque complète de la file (items
  avec leurs `streamCandidates`, voir §1) à chaque `addToQueue` ; suffisant pour
  un bureau, mais c'est le même fichier qui transporte les URL expirées.
- Trois paquets `@dnd-kit` pour réordonner une liste : le glisser-déposer HTML5
  natif suffit (échelon 4).
- `react-virtual` pour une file : utile seulement au-delà de quelques milliers
  de lignes.

### (c) Plan de portage minimal pour Auris

**Déjà présent** : repeat off/all/one et shuffle
(`crates/auris-player/src/queue.rs`, fonctions pures `next_index`,
`prev_index`, `next_index_skip_ai`), routes `/api/player/shuffle`,
`/api/player/repeat`, `/api/queue/move`, `/api/queue/add-next`,
`DELETE /api/queue/{index}` ; glisser-déposer **natif** HTML5
(`ui/src/views/Queue.tsx:42-46`, `draggable`, `onDragOver`, `onDrop`) ;
MediaSession (§11).

**Écart 1 — le shuffle d'Auris répète.** `next_index` tire
`rand % n` en évitant seulement la piste courante : sur 10 pistes, une même
piste peut revenir avant que les autres aient joué, et sans repeat la lecture
aléatoire ne s'arrête jamais. C'est le défaut que `PlayOrder` corrige.

- Crate : `auris-player`, logique pure dans `queue.rs` (256 lignes) :
  `pub(crate) struct ShuffleOrder { order: Vec<usize>, cursor: usize }` avec
  `new(len, current, rand)` (Fisher-Yates avec le `rand: u64` déjà injecté),
  `next(repeat) -> Option<usize>` (fin de permutation = `None` sauf
  `RepeatMode::All` → nouvelle permutation), `prev()`, `on_insert(at)`,
  `on_remove(at)`, `on_move(from, to)`.
- État : un champ `shuffle_order: Option<ShuffleOrder>` dans la structure
  `Engine` privée (pas dans `PlayerState`/`auris-core` : rien à exposer), construit
  à `set_shuffle(true)` et invalidé par les mutations de file ; branché dans
  `engine/transport.rs` (125 lignes) à la place de l'appel `next_index` quand
  shuffle est actif. `engine.rs` (2333 lignes) ne reçoit que le champ : découpe
  `refactor/` préalable si la revue l'exige.
- Hors chemin temps réel (thread de commande de l'engine), aucune allocation dans
  `render_samples`.
- ≈ 60 lignes + tests (permutation complète, pas de doublon avant
  épuisement, insert/remove/move).

**Écart 2 — la file ne survit pas au redémarrage.** Aucune persistance de la
file trouvée (`grep` sur `crates/` : ni `queue.json`, ni arbre sled de file).
Or l'auto-update (canal nightly par défaut) redémarre le binaire : la file
est perdue. Nuclear, lui, la recharge.

- Crate : binaire `crates/auris` (nouveau `queue_store.rs`) ; déplacer
  `auris-web/src/json_store.rs` (écriture atomique + `.corrupt`) dans
  `auris-core` puisqu'il servirait à deux crates (règle 1), coût net nul.
- Donnée : `<data-dir>/queue.json` =
  `{ "tracks": [Track], "index": Option<usize>, "position_secs": f64, "shuffle": bool, "repeat": RepeatMode }`
  — `Track` porte `uri` (résolue à la lecture), jamais d'URL de flux : le piège
  de Nuclear est évité par construction.
- Écriture : tâche tokio toutes les 5 s si le hash de `(queue ids, index)`
  a changé, et à l'arrêt propre ; restauration au démarrage **en pause** via
  la méthode d'engine que sert déjà `POST /api/queue`.
- ≈ 50 lignes + tests. Aucune route, aucun message WS.

**Virtualisation** : ne pas ajouter `react-virtual`. Si une file de plusieurs
milliers de lignes est mesurée lente (profil avant/après), une règle
`content-visibility: auto; contain-intrinsic-size: 0 40px` sur les lignes de
`Queue.tsx` suffit (échelon 4, 1 ligne CSS). Sans mesure : YAGNI.

---

## 5. Favoris (albums, artistes, pistes + compatibilité OpenSubsonic)

### (a) Comment Nuclear le code

- `player/src/stores/favoritesStore.ts` (132 lignes) + `services/favoritesHost.ts`
  + `views/Favorites` (≈ 380 lignes) : `favorites.json` (`LazyStore`), trois
  listes de `FavoriteEntry { ref, addedAtIso }` où `ref` est **un instantané
  complet** (`Track`, `AlbumRef`, `ArtistRef`) identifié par
  `source: { provider, id }` ; index `Set` mis en cache par `WeakMap`.
- Pas de serveur Subsonic.

### (b) Verdict Ponytail

- Stocker l'instantané (et non un identifiant de bibliothèque) est ce qui permet
  de mettre en favori une piste de streaming : c'est **l'idée à garder**.
- `WeakMap` de `Set` pour tester l'appartenance de quelques centaines
  d'éléments : optimisation prématurée.

### (c) Plan de portage minimal pour Auris

**Déjà présent** : arbre sled `favs` (`auris-library/src/lib.rs:30`),
`toggle_favorite`, `favorite_{tracks,albums,artists}`, routes
`GET /api/favorites`, `POST /api/favorites/toggle`, `GET /api/favorites/resolved`,
`FavHeart.tsx` ; Subsonic `star`, `unstar`, `getStarred2`
(`auris-web/src/subsonic.rs:435-457`), sauvegarde/restauration
(`restore_favorites`).

**Écart 1 — une piste distante ne peut pas être favorite.** `Favorites` ne
contient que des identifiants, et `favorite_tracks()` filtre par
`self.track(id)` (arbre `tracks` de la bibliothèque) : une piste Qobuz, Tidal ou
YouTube jouée hors bibliothèque disparaît en silence.

- Crate : `auris-library`, nouveau module `remote.rs` (la `lib.rs` est à 1685
  lignes) : arbre sled `remote_tracks`, clé = `Track.id`, valeur = `Track`
  sérialisé (déjà dans `auris-core`, aucun nouveau modèle) ;
  `track(id)` retombe sur `remote_tracks` quand l'arbre `tracks` ne l'a pas.
- Garde : refuser un `Track.uri` `http(s)://` contenant `?` (URL signée
  probable) — leçon du §1.
- Route : `POST /api/favorites/toggle` accepte un champ optionnel
  `track: Track` (instantané à stocker) ; aucune route nouvelle.
- ≈ 40 lignes + tests. Débloque aussi le §6 (playlists) et la sauvegarde
  d'une playlist Spotify (#832) avec ses pistes absentes de la bibliothèque.

**Écart 2 — compatibilité OpenSubsonic incomplète** (vérifié par lecture de
`subsonic.rs`) :

- aucun attribut `starred` dans `child()` ni `album_json()` : Symfonium,
  DSub, etc. n'affichent pas le cœur sur les listes ; ≈ 6 lignes ;
- `getStarred` (v1) absent, seul `getStarred2` répond : alias ≈ 3 lignes ;
- `star`/`unstar` ne lisent qu'un `id` : les paramètres sont un
  `Query<HashMap<String, String>>` (ligne 237), qui garde **le dernier** des
  `id` répétés — un client qui met 5 pistes en favori n'en enregistre qu'une ;
  passer à `Query<Vec<(String, String)>>` pour ces deux méthodes ≈ 15 lignes.
- `subsonic.rs` est à 640 lignes : le découper d'abord (`subsonic/mod.rs`
  transport, `subsonic/browse.rs`, `subsonic/write.rs`), puis ajouter.

---

## 6. Playlists (CRUD, dossiers, import/export, import par URL Spotify)

### (a) Comment Nuclear le code

- ≈ 2840 lignes : `stores/playlistStore.ts` (288), `stores/PlaylistIndexTree.ts`
  (161, arbre de dossiers avec immer), `services/playlistFileService/`
  (un fichier JSON par playlist + index + vignettes), `services/playlistImport.ts`
  (formats `nuclear`, `nuclear-legacy`, `nuclear-legacy-config`, schémas zod),
  vues `Playlists`, `PlaylistDetail`, `PlaylistImport`.
- Import par URL : `views/PlaylistImport/usePlaylistFromProvider.ts` cherche un
  plugin dont `matchesUrl(url)` est vrai et appelle `fetchPlaylistByUrl(url)`
  (`plugin-sdk/src/types/playlists.ts:15`). Spotify sans compte vient d'un
  **plugin tiers** (token anonyme TOTP + GraphQL `pathfinder`, détail dans la
  note vault `inv-832-spotify-token-nuclear`).
- Pas d'import/export M3U : les formats sont propres à Nuclear.

### (b) Verdict Ponytail

- **Dossiers de playlists** (`PlaylistIndexTree` + immer + index) : 161 lignes
  plus l'UI pour un besoin qui apparaît au-delà de 50 playlists : YAGNI pour
  un foyer.
- Trois formats d'import maison et aucun format standard : l'inverse de ce
  qu'un utilisateur attend (M3U8 est lu par tous les lecteurs).
- Un fichier JSON par playlist + un index : deux sources de vérité qu'il faut
  garder cohérentes.
- Le flux Spotify par plugin repose sur des secrets qui tournent toutes les
  heures (note vault) : coût de maintenance permanent, hors du dépôt Nuclear.

### (c) Plan de portage minimal pour Auris

**Déjà présent** : arbre sled `playlists`, CRUD complet
(`create_playlist`, `add_to_playlist`, `update_playlist`, `delete_playlist`),
playlists intelligentes (`SmartRules`), épinglage (`pins`), partage (`shares`),
routes `GET|POST /api/playlists`, `GET|PATCH|DELETE /api/playlists/{id}`,
`/play`, `/add` (carte `auris-api-surface`), Subsonic `getPlaylists`/`getPlaylist`,
lien Spotify → pistes (`POST /api/spotify/resolve`, `spotify_links.rs` +
`spotify_match.rs`), parseur M3U (`auris-sources/src/http/playlist.rs:10`,
`parse_m3u`).

**À porter :**

1. **Export M3U8** — `GET /api/playlists/{id}/m3u` : `#EXTM3U` puis
   `#EXTINF:<secs>,<artist> - <title>` + `uri` (chemin local pour `src://local`,
   URI sinon). Logique pure `to_m3u(&[Track]) -> String` dans `auris-library`
   (module `m3u.rs`), handler d'une ligne dans un routeur
   `playlist_files::router()` fusionné comme `spotify_links::router()`. ≈ 25 lignes.
2. **Import M3U8** — `POST /api/playlists/import` (corps texte, 1 Mo max) :
   `parse_m3u` existant, puis correspondance par l'arbre `by_uri` de la
   bibliothèque, sinon instantané `remote_tracks` (§5) ; réponse
   `{ playlist, unmatched: usize }`. ≈ 40 lignes.
3. **Playlists Subsonic en écriture** : `createPlaylist`, `updatePlaylist`,
   `deletePlaylist` appellent les fonctions existantes de `auris-library`
   (≈ 40 lignes, après la découpe de `subsonic.rs` du §5).
4. **Import par URL Spotify sans compte** : **ne rien porter ici.** Le flux
   token/pathfinder est l'objet de #832 (en cours, autre agent ; transposition
   prévue dans `auris-sources/src/spotify_web/`, voir la note vault). Une fois
   #832 fusionné, « Enregistrer comme playlist » = un appel
   `POST /api/playlists` avec les pistes de `/api/spotify/resolve`, à condition
   que le §5 (pistes distantes) soit fait, sinon les pistes hors bibliothèque
   sont perdues par `playlist()` (`lib.rs:709-718`, filtre `self.track(tid)`).

Rejeté : dossiers, formats JSON maison, vignettes pré-calculées.

---

## 7. Système de plugins et store (SDK, sécurité, registre)

### (a) Comment Nuclear le code

- `services/plugins/` (≈ 1740 lignes) + `packages/plugin-sdk` (≈ 2880 lignes)
  + `stores/pluginStore.tsx` + vue `Plugins`.
- Compilation **dans l'application** : `pluginCompiler.ts` embarque
  `esbuild-wasm` pour transpiler le TypeScript d'un plugin au chargement.
- Exécution : `PluginLoader.ts:37`
  `new Function('exports', 'module', 'require', code)(…)` dans le **contexte
  principal** de la webview ; `require` limité à une liste de modules, mais
  le code a accès à `window`, `fetch` et aux commandes Tauri `invoke`.
- `permissions` du manifeste : lues et validées (`pluginManifest.ts`,
  `pluginStore.tsx:79` avertit des permissions inconnues), **jamais
  appliquées** (aucun contrôle trouvé à l'appel).
- Store : `apis/pluginMarketplaceApi.ts` lit
  `cdn.jsdelivr.net/gh/NuclearPlayer/plugin-registry@1/plugins.json` ;
  `pluginDownloader.ts` vérifie le sha256 du zip **contre la valeur du même
  registre** ; mise à jour automatique (`pluginAutoUpdate.ts`).

### (b) Verdict Ponytail

- **Sécurité** : un plugin a les droits de l'application ; les permissions sont
  décoratives ; le sha256 venant du même registre que l'URL prouve l'intégrité
  du transfert, pas l'origine. L'auto-update des plugins pousse donc du code
  arbitraire sans geste humain.
- `esbuild-wasm` (≈ 10 Mo) dans un lecteur de musique pour éviter aux auteurs de
  publier du JavaScript compilé : sur-ingénierie.
- 20 « hosts » du SDK (`queueHost`, `favoritesHost`, `playlistsHost`…) : chaque
  fonctionnalité existe en double, une fois pour l'UI, une fois pour les
  plugins.

### (c) Plan de portage minimal pour Auris

**Déjà présent, et plus sûr** : `crates/auris-plugins` (478 lignes + catalogue
370) — un plugin est un **processus séparé** qui parle JSON-RPC 2.0 sur stdio,
lignes plafonnées à 1 Mo, délai de 10 s, processus tué s'il ne répond pas ;
catalogue `index.json` en HTTPS (1 Mo max) avec sha256 ; routes
`auris-web/src/plugins/` ; vue `Plugins.tsx`.

**Rien à porter de Nuclear.** Le point faible commun (sha256 servi par le même
catalogue) est déjà traité côté Auris par PONYTAIL_AUDIT « Must fix » n°1
(CORS et `registry_url`). Si l'on veut l'authenticité, la brique existe :
`verify_minisign` de `auris-updater/src/verify.rs` signerait `index.json` ; la
rendre partagée la ferait passer dans `auris-core` (règle 1). Hors périmètre de
cet audit, à ouvrir comme issue séparée si mjcc30 le souhaite.

---

## 8. Thèmes (intégrés + CSS personnalisé performant)

### (a) Comment Nuclear le code

- `packages/themes` (≈ 400 lignes + 4 thèmes CSS de 70 lignes) : thème de base =
  attribut `data-theme-id` sur `<html>` ; thème « avancé » = JSON
  `{ vars, dark }` validé par zod (`advanced/schema.ts`), migré v1 → v2
  (`migrate.ts`), converti en **variables CSS uniquement**
  (`generator.ts` : `:root{--x: y}` et `[data-theme='dark']{…}`), injecté dans un
  seul `<style id="advanced-theme">`.
- `withTransitionsSuspended()` (`themes/src/index.ts`) : pose
  `data-transitions="suspended"` le temps de deux `requestAnimationFrame` pour
  qu'aucune transition CSS ne s'anime pendant le changement de thème.
- Registre de thèmes sur jsDelivr (`apis/themeRegistryApi.ts`), surveillance
  de dossier (`advancedThemeWatcher.ts`). ≈ 930 lignes au total.

### (b) Verdict Ponytail

- **Bon choix de conception** : pas de CSS arbitraire, seulement des
  variables. Le navigateur recalcule des valeurs, pas des sélecteurs ; un
  thème ne peut pas casser la mise en page ni ajouter `backdrop-filter` sur
  chaque carte. C'est la vraie réponse au « CSS personnalisé lent ».
- La migration v1 → v2 des noms de jetons montre le coût caché : chaque
  renommage de variable casse les thèmes publiés.
- La surveillance de fichier (`watch`) sert les auteurs de thèmes, pas les
  utilisateurs : YAGNI.

### (c) Plan de portage minimal pour Auris

**Déjà présent** : thèmes intégrés dark/light/system, packs CSS servis par
`GET /api/packs/theme/{file}` (intégrés ou déposés dans `<data-dir>/themes/`),
envoi `POST /api/packs/theme/{file}`, catalogue communautaire
(`packs/catalog.rs`, `themeCatalog.ts`), réglages par thème (#155), jetons
CSS (`styles-tokens*.test.ts`). Auris accepte donc déjà du CSS personnalisé —
plus permissif que Nuclear.

**À porter : seulement la suspension des transitions** au changement de pack.

- `ui/src/appearance.ts` (40 lignes) : `withTransitionsSuspended(fn)` (8 lignes,
  même mécanisme : attribut + double `requestAnimationFrame`) ;
  `styles.css` : `[data-transitions="suspended"] * { transition: none !important; }`
  (le fichier est en CRLF : patcher sans réécrire les fins de ligne) ;
  l'appel dans `App.tsx:68-79` (échange du `<link id="auris-theme-pack">`) se fait
  en enveloppant le code existant, sans ajouter de logique au fichier de 806
  lignes.
- ≈ 10 lignes + test vitest. UI : captures avant/après et accord de mjcc30
  (règle 5).
- **Non mesuré** : aucune lenteur de changement de thème n'est constatée chez
  Auris aujourd'hui ; ne le faire que si un clignotement est observé
  (capture Playwright avant/après). Rejeté : schéma JSON de variables (Auris a
  déjà des packs), surveillance de dossier, migration de jetons.

---

## 9. Serveur MCP et skills d'agent

### (a) Comment Nuclear le code

- `src-tauri/src/mcp/` (≈ 2330 lignes) : `rmcp` 3.12 (transport HTTP
  « streamable », sessions), port 8800-8809 sur 127.0.0.1 ; **4 outils
  génériques** (`tools.rs`) : `list_methods`, `method_details`,
  `describe_type`, `call(method, params)` ; `skills.rs` (382 lignes) sert
  6 skills embarqués par `rust-embed` (`src-tauri/skills/nuclear*/SKILL.md` +
  références, ≈ 1250 lignes de markdown).
- `mcp/metadata.rs` : **1583 lignes** de `json!` écrits à la main décrivant les
  méthodes, alors que les mêmes descriptions existent en TypeScript dans
  `plugin-sdk/src/mcp/*.meta.ts` (13 fichiers, 751 lignes). Aucun générateur
  trouvé dans le dépôt (`packages/tools/src` ne traite que les releases).
- Exécution : `call` → `bridge/bridge.rs` émet un évènement Tauri avec un
  `trace_id`, attend la réponse 30 s dans une `HashMap` de `oneshot` → côté
  React `services/bridge/bridgeDispatcher.ts` → les hosts du SDK → les stores
  zustand. Aller-retour Rust → JS → Rust pour chaque appel.
- Pas de contrôle `Host`/`Origin` vu dans `mcp/mod.rs`, alors que l'API HTTP
  voisine en a un (`http_api/access.rs`, 176 lignes).

### (b) Verdict Ponytail

- **Pont Rust ↔ React inutile pour Auris** : il n'existe que parce que l'état de
  Nuclear vit dans la webview.
- **Double maintenance** : 1583 lignes Rust qui recopient 751 lignes TS ; toute
  méthode ajoutée au SDK doit l'être deux fois.
- 4 outils « méta » (`list_methods` puis `call`) au lieu d'outils typés :
  l'agent paie deux à trois appels par action et le schéma MCP n'aide plus le
  modèle.
- `rmcp` + sessions + skills MCP : beaucoup de surface pour « lire la file,
  lancer une piste ».

### (c) Plan de portage minimal pour Auris

**Déjà présent** : `.agents/skills/` (`auris-verify`, `auris-projections`) — ce
sont des skills **de développement**, pour les agents qui codent Auris, pas pour
piloter le lecteur. Aucun MCP aujourd'hui (`grep -i mcp` sur `crates/` et
`ui/src` : rien).

**À porter (valeur moyenne, public restreint aux utilisateurs d'agents) :** un
MCP **sans pont et sans dépendance**.

- Crate : `auris-web` (transport, règle 2), nouveau module `mcp.rs`
  `pub(crate)`, < 500 lignes, fusionné dans le routeur **`protected`**
  (`lib.rs:571-578`) pour hériter du jeton d'accès et des contrôles
  d'origine ; une ligne `.merge(mcp::router())`.
- Protocole : `POST /mcp`, JSON-RPC 2.0, réponses JSON simples (le transport
  « streamable HTTP » autorise une réponse `application/json` sans SSE),
  sans session : `initialize`, `tools/list`, `tools/call`. `serde_json` et axum
  suffisent : **pas de `rmcp`**.
- Outils typés, chacun = un appel direct déjà existant :
  `search(query)` → `library.search` + `sources.search_sources_filtered` ;
  `queue_get` → `engine.state()` ; `queue_add(uri, next: bool)` → mêmes
  fonctions que `/api/queue/add` et `/add-next` ; `player(action)` →
  play/pause/next/prev/seek ; `favorite_toggle(kind, id)` ;
  `playlists_list`, `playlist_play(id)`.
- Exclus volontairement : réglages, système de fichiers, mise à jour,
  extinction (mêmes risques que PONYTAIL_AUDIT n°1).
- Skills : pas de serveur de skills. Les `description` des outils suffisent ;
  au besoin un `docs/en/MCP.md` pour l'humain.
- ≈ 220 lignes + tests (aller-retour JSON-RPC sur `127.0.0.1`, jamais `0.0.0.0`).
- Cartes : `auris-api-surface` gagnera `POST /mcp` (à citer dans la PR) ;
  `auris-cargo-workspace` inchangée.

---

## 10. Mises à jour automatiques et écran « Quoi de neuf »

### (a) Comment Nuclear le code

- `tauri-plugin-updater` (signature minisign, `latest.json` sur les releases
  GitHub, `src-tauri/tauri.conf.json:87-93`) piloté par
  `stores/updaterStore.ts` (121 lignes : vérifier, télécharger avec
  progression, installer, relancer ; `core.updates.autoInstall`).
- « What's new » : `views/WhatsNew/` (≈ 160 lignes) affiche
  `player/changelog.json` (**35 Ko maintenus à la main**, embarqués dans le
  bundle) en frise chronologique avec étiquettes colorées et contributeurs.

### (b) Verdict Ponytail

- Updater : délégué au plugin Tauri, propre et minimal.
- `changelog.json` : une deuxième source de vérité à côté des notes de release
  GitHub, à écrire à la main et livrée en entier à chaque version.
- La vue n'est qu'une page du menu : rien ne la montre après une mise à jour.

### (c) Plan de portage minimal pour Auris

**Déjà présent, au moins équivalent** : `crates/auris-updater` (canaux
stable/nightly, vérification minisign obligatoire des nightlies sans repli
sha256, `verify.rs`), routes `GET|POST /api/system/update`,
`/channel`, `/restart`, `UpdateModal.tsx` qui affiche les notes de release
(`updatenotes.ts`, parseur sans HTML injecté, #496), `UpdateInfo.notes`
(`auris-core/src/model.rs:774`).

**À porter : l'écran « Quoi de neuf » après mise à jour, sans changelog maison.**

- UI seulement : au démarrage, si `UpdateInfo.current_version` diffère de
  `localStorage["auris.seen_version"]` et que `update_available` est faux
  (donc `notes` = notes de la version installée), ouvrir `UpdateModal` en mode
  lecture (`parseReleaseNotes` existant), puis mémoriser la version. Première
  installation (clé absente) : mémoriser sans afficher.
- Logique pure `shouldShowWhatsNew(info, seen): boolean` dans `updatenotes.ts`
  (+ tests vitest) ; l'appel depuis `App.tsx` réutilise le montage existant de
  `UpdateModal` (ligne 769).
- ≈ 25 lignes, zéro route, zéro Rust. i18n : une clé (« Quoi de neuf ») dans
  `en.json`. UI : captures + accord de mjcc30.

---

## 11. Raccourcis clavier et MediaSession

### (a) Comment Nuclear le code

- `player/src/shortcuts/` + `stores/shortcutsStore.ts` + vue
  `KeyboardShortcuts` (≈ 470 lignes) : 9 commandes (`commands.ts`), touches
  **reconfigurables** et persistées, dépendance `react-hotkeys-hook`.
- `src-tauri/src/media_controls/` (≈ 390 lignes, crate `souvlaki` en git rev,
  MPRIS/SMTC/MPNowPlaying) : touches média **du système d'exploitation**,
  alimentées depuis React par le pont.

### (b) Verdict Ponytail

- Raccourcis reconfigurables : une vue, un store et une dépendance pour
  9 touches ; personne ne rebinde « Espace = lecture ». YAGNI.
- `souvlaki` épinglé sur un commit git : dette de mise à jour ; justifié pour
  une application de bureau, pas pour un serveur sans écran.

### (c) Plan de portage minimal pour Auris

**Déjà présent** : `ui/src/shortcuts.ts` (Espace, ←/→ ±10 s, ↑/↓ volume ±5 %, M
muet, saisie ignorée par `isEditableTarget`) ; MediaSession complète
(`App.tsx:391-420` : métadonnées, `playbackState`, play/pause/précédent/
suivant/seek). Côté système, Auris est contrôlable par MPD, Subsonic et
Volumio : les touches média du serveur n'ont pas d'usage.

**À porter : deux commandes manquantes**, piste suivante / précédente.

- `shortcuts.ts` : `ShortcutAction` gagne `{ type: "next" } | { type: "prev" }`,
  `playerShortcut(key, ev)` reconnaît `Shift+→` / `Shift+←` (les flèches seules
  restent le seek d'Auris, à ne pas casser) ; l'appel côté `App.tsx` mappe sur
  `api.next()`/`api.prev()` déjà utilisés par MediaSession.
- ≈ 10 lignes + tests vitest. Rejeté : rebinding, `react-hotkeys-hook`,
  `souvlaki`.

---

## 12. i18n légère

### (a) Comment Nuclear le code

- `packages/i18n` (63 lignes) : `i18next` + `react-i18next`, **10 langues
  importées statiquement** (`i18n.ts` : `import de_DE from './locales/de_DE.json'`…),
  ≈ 297 Ko de JSON dans le bundle, 9 espaces de noms, `useSuspense: true`.
  Pluriels par `count` (`t('seeMore', { count })`). Traductions via Crowdin
  (`crowdin.yml`).

### (b) Verdict Ponytail

- Toutes les langues chargées pour en afficher une : ≈ 270 Ko inutiles par
  utilisateur.
- Deux dépendances pour une table de correspondance de chaînes.

### (c) Plan de portage minimal pour Auris

**Déjà présent, et plus léger** : `ui/src/i18n.ts` (40 lignes, aucune
dépendance) — la clé est le texte français, le pack de la langue active est
chargé **à la demande** par `GET /api/packs/locale/{lang}.json`, packs
communautaires dans `<data-dir>/locales/`, envoi
`POST /api/packs/locale/{file}` ; contrôle `tools/i18n-audit.py` en CI.

**Rien à porter.** Seul manque observé : les pluriels. `en.json` contient
6 chaînes en « (s) » (ex. `"{count} piste(s) en cache"`). Si mjcc30 veut les
corriger : `tn(one, other, n)` de 5 lignes dans `i18n.ts` (sélection par
`n === 1`, suffisant pour fr/en) + tests ; `Intl.PluralRules` (natif, échelon 4)
seulement si une langue à pluriels complexes arrive. Sans demande : YAGNI.

---

## Roadmap — classée par valeur utilisateur / lignes ajoutées au binaire

Valeur : 3 = touche la plupart des foyers, 2 = un usage courant, 1 = confort.
Lignes = code de production estimé (tests en plus, non comptés). Ratio =
valeur × 100 / lignes. Prérequis = découpe `refactor/` imposée par la règle 4
ou dépendance d'une autre issue.

| Rang | Portage | § | Crate / fichier | Lignes | Valeur | Ratio | Prérequis |
|---|---|---|---|---|---|---|---|
| 1 | Raccourcis piste suivante / précédente (`Shift+←/→`) | 11 | `ui/src/shortcuts.ts` | 10 | 1 | 10,0 | UI : captures + accord mjcc30 |
| 2 | Subsonic : attribut `starred`, alias `getStarred`, `star`/`unstar` multi-id | 5 | `auris-web/src/subsonic/` | 25 | 2 | 8,0 | découpe de `subsonic.rs` (640) |
| 3 | File d'attente persistée au redémarrage | 4 | `crates/auris/src/queue_store.rs`, `json_store` → `auris-core` | 50 | 3 | 6,0 | — |
| 4 | Shuffle sans répétition (`ShuffleOrder`) | 4 | `auris-player/src/queue.rs`, `engine/transport.rs` | 60 | 3 | 5,0 | un champ dans `engine.rs` (2333) |
| 5 | Pistes distantes en favori (arbre `remote_tracks`) | 5 | `auris-library/src/remote.rs` | 40 | 2 | 5,0 | découpe de `auris-library/src/lib.rs` (1685) |
| 6 | « Quoi de neuf » après mise à jour | 10 | `ui/src/updatenotes.ts`, `App.tsx` | 25 | 1 | 4,0 | UI : captures + accord mjcc30 |
| 7 | Export M3U8 d'une playlist | 6 | `auris-library/src/m3u.rs` + routeur dédié `auris-web` | 25 | 1 | 4,0 | — |
| 8 | Titres populaires (historique local) sur la page artiste | 2 | `auris-library/src/top.rs`, `artistinfo.rs` | 35 | 1 | 2,9 | même découpe que le rang 5 |
| 9 | Import M3U8 (`by_uri` puis `remote_tracks`) | 6 | `auris-library/src/m3u.rs` | 40 | 1 | 2,5 | rangs 5 et 7 |
| 10 | Playlists Subsonic en écriture | 6 | `auris-web/src/subsonic/write.rs` | 40 | 1 | 2,5 | rang 2 |
| 11 | Serveur MCP direct (sans pont, sans `rmcp`) | 9 | `auris-web/src/mcp.rs` | 220 | 2 | 0,9 | — |
| 12 | Lien Spotify enregistré comme playlist Auris figée — [#843](https://github.com/mjcc30/auris/issues/843) | 6, 13 | `auris-library` (playlists) | — | — | — | [#841](https://github.com/mjcc30/auris/issues/841) ; UI : captures + accord mjcc30 |
| 13 | Ordre des sources de flux réglable — [#844](https://github.com/mjcc30/auris/issues/844) | 1, 13 | `auris-core` (réglage), `auris-sources/src/spotify_match.rs` | — | — | — | fusion de #832 ; UI : captures + accord mjcc30 |
| 14 | État de santé des plugins dans Réglages → Plugins — [#845](https://github.com/mjcc30/auris/issues/845) | 7, 13 | `auris-plugins`, Réglages → Plugins | — | — | — | UI : captures + accord mjcc30 |
| 15 | Journal d'écoute (fini, sauté, durée écoutée) — [#846](https://github.com/mjcc30/auris/issues/846) | 13 | `auris-core/src/model.rs` (`HistoryEntry`), `/api/listens/stats` | — | — | — | découpe de `model.rs` (959) |

Rangs 12 à 15 : issues ouvertes après les mesures sur l'application installée
(§13), non chiffrées en lignes ni en valeur ; elles se placent après le rang 11
tant qu'aucune estimation ne les reclasse.

**Conditionnels** (hors classement tant que la condition n'est pas remplie) :

| Portage | § | Lignes | Valeur | Ratio | Condition |
|---|---|---|---|---|---|
| Repli sur candidats `spotify:track` | 1 | 30 | 1 | 3,3 | fusion de #832 (fichiers en cours) |
| Suspension des transitions au changement de thème | 8 | 10 | 1 | 10,0 | un clignotement mesuré (capture Playwright) |
| Pluriels `tn()` | 12 | 5 | 1 | 20,0 | demande de mjcc30 |

**Ordre conseillé** : le ratio favorise les petits gestes, mais les deux
portages de valeur 3 (rangs 3 et 4) sont ceux qu'un foyer remarque : une file
perdue à chaque mise à jour nightly, un aléatoire qui rejoue les mêmes
pistes. Faire 2 → 3 → 4 → 5 (le rang 5 débloque 9, 10 et la sauvegarde des
playlists Spotify après #832), puis les rangs UI groupés pour une seule
séance de captures avec mjcc30, le MCP en dernier.

**Ce qu'Auris ne doit pas reprendre de Nuclear** (≈ 11 000 lignes de Nuclear hors tests, comptées ci-dessus) :
le pont Rust ↔ React et les 1583 lignes de `metadata.rs`, `rmcp`,
`esbuild-wasm` et l'exécution de plugins par `new Function`, le proxy de flux
CORS `*`, le service distant de vérification de flux, le lecteur MSE
`packages/hifi`, les dossiers de playlists, les formats d'import maison, le
`changelog.json` manuel, le rebinding de raccourcis, `souvlaki`, le chargement
statique de 10 langues, `@dnd-kit` et `react-virtual` pour la file.

---

## 13. Mesures sur l'application installée (2026-12-20)

Complément de l'audit du code ci-dessus. Mesures de Kiwi sur Nuclear 1.59.0
installé chez mjcc30 (23 plugins), et passage de REA 7.2.0 (outil de
rétro-ingénierie) sur l'exe.

1. **Flux YouTube ([#832](https://github.com/mjcc30/auris/issues/832)).**
   Nuclear appelle yt-dlp avec
   `-f bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio --extractor-args youtube:player_client=default,-tv_samsung --no-playlist`,
   sans cookies (chaînes relevées dans le binaire avec REA). Dans le yt-dlp
   nightly 2026.12.18, `default` = client visionOS seul. Le bot-check YouTube
   est une limite de débit glissante : la même vidéo passe, puis est bloquée
   12 s plus tard après 2 ou 3 extractions. Nuclear tient parce qu'il résout
   un titre à l'avance, garde les liens en cache (environ 6 h) et redemande
   un lien expiré (403) tout seul. Auris déclenche lui-même le blocage par sa
   tempête de sauts, et son 2e essai (`android,tv,web_safari`) échoue toujours
   (bot-check ou DRM). Une URL googlevideo valide se lit sans problème avec
   ffprobe : le décodage d'Auris n'est pas en cause.
2. **Autres plugins de flux**, mesurés sur 3 titres : Monochrome = 401 sur
   `/track/<id>` et mauvais titre ; SoundCloud anonyme = extraits de 30 s
   (policy `SNIP`) pour les titres de label, rien pour `MONETIZE` ; Bandcamp =
   1er résultat sans score, donc mauvais titre ; NetEase et NuclearTube passent
   par yt-dlp. Aucun ne remplace YouTube.
3. **Bouton « Verify »** (`nukeop/nuclear`,
   `packages/player/src/services/streamVerification.ts`) : 10 à 18 vidéos
   candidates par titre, choix de l'utilisateur gardé en local, service
   communautaire optionnel (`POST /mappings/top`, validé à partir d'un score
   de 3). Leçon : retenir localement la vidéo choisie (intégré au correctif
   #832).
4. **Import d'une playlist Spotify** en playlist locale figée
   (`playlists/<uuid>.json` + `index.json`, champ `origin`) →
   [#843](https://github.com/mjcc30/auris/issues/843) (prérequis
   [#841](https://github.com/mjcc30/auris/issues/841)).
5. **Un fournisseur actif par rôle** (métadonnées, flux, accueil, playlists,
   découverte ; paroles toutes en parallèle) →
   [#844](https://github.com/mjcc30/auris/issues/844).
6. **Page Plugins** : temps de chargement par plugin, alerte sur permission
   inconnue, échec de chargement visible (`nuclear-plugin-bandcamp-dashboard`)
   → [#845](https://github.com/mjcc30/auris/issues/845).
7. **Historique** : `history.db` SQLite avec `play_events` (`started`,
   `paused`, `resumed`, `seeked`, `finished`, `skipped`, `stopped`) →
   [#846](https://github.com/mjcc30/auris/issues/846).
8. **Tauri mesuré** : 8 processus, 724 Mo de mémoire privée, 180 s de CPU
   (WebView2 compris). Conclusion : le modèle d'Auris (serveur Rust +
   navigateur ou PWA, tourne sur un Pi) reste préférable ; pas de passage à
   Tauri.
9. **À égalité** : serveur MPD, Discord Rich Presence (module `rich_presence`
   d'Auris), serveur MCP (déjà au §9).
