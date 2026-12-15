# AUDIT_REPORT.md — mesure et cibles de refactoring (2026-12-15, base 87a380f)

Audit quantitatif demandé par le plan de nettoyage. Les constats qualitatifs
(bugs, sécurité, temps réel) sont dans [PONYTAIL_AUDIT.md](PONYTAIL_AUDIT.md).

**Méthode** : fichiers suivis par git (`git ls-files`), hors `target/`,
`node_modules/`, `ui/dist/`, `.vibe/`, `*.lock`, `package-lock.json`.
LOC = lignes non vides ; « lignes » du Top = lignes physiques (`wc -l`).
Pas de `cloc` installé : script Python équivalent (stdlib). Aucune compilation.

## 1. Volume par langage

| Langage | LOC (non vides) | Fichiers |
|---|---:|---:|
| Rust | 63 347 | 186 |
| TypeScript (ts/tsx) | 17 681 | 168 |
| Markdown | 7 633 | 92 |
| JavaScript (mjs/js) | 2 996 | 12 |
| YAML | 2 824 | 24 |
| Python | 2 494 | 25 |
| CSS | 1 384 | 3 |
| JSON | 1 007 | 6 |
| Shell | 690 | 6 |
| TOML | 468 | 16 |

Code utile (Rust + TS/JS + CSS + Python + Shell) : **≈ 88 600 LOC**, loin
des 135 000 lignes du plan (qui comptait lockfiles, docs et artefacts).

## 2. Volume par unité (langages de code)

| Unité | LOC | Part |
|---|---:|---:|
| auris-web | 30 316 | 34 % |
| ui | 21 693 | 24 % |
| auris-sources | 12 605 | 14 % |
| auris-player | 10 128 | 11 % |
| auris-core | 4 059 | 5 % |
| tools | 2 475 | 3 % |
| auris-library | 2 440 | 3 % |
| auris (binaire) | 1 538 | 2 % |
| auris-plugins | 1 198 | 1 % |
| auris-updater | 993 | 1 % |
| packaging + scripts racine + fuzz | 1 147 | 1 % |

`auris-web` porte à lui seul **48 % du Rust** : ce n'est pas une couche de
transport, il héberge une quinzaine de services métier (multiroom, downloads,
podcasts, radios, recorder, ripcd, bluetooth, cast, lastfm, spotify, dlna…).

## 3. Fichiers > 500 lignes (crates/ + ui/src) : 44 — Top 25

| # | Lignes | Fichier |
|---:|---:|---|
| 1 | 3 940 | crates/auris-web/src/lib.rs |
| 2 | 2 421 | crates/auris-player/src/engine.rs |
| 3 | 1 963 | crates/auris-library/src/lib.rs |
| 4 | 1 849 | crates/auris-sources/src/tidal.rs |
| 5 | 1 705 | ui/src/api.ts |
| 6 | 1 704 | crates/auris-sources/src/qobuz.rs |
| 7 | 1 656 | ui/src/views/Settings.tsx |
| 8 | 1 474 | ui/src/styles.css |
| 9 | 1 359 | crates/auris-core/src/settings.rs |
| 10 | 1 340 | crates/auris-player/src/output.rs |
| 11 | 1 128 | crates/auris-core/src/model.rs |
| 12 | 1 120 | crates/auris-web/src/bluetooth.rs |
| 13 | 1 081 | crates/auris-web/src/dlna_renderer.rs |
| 14 | 1 058 | crates/auris-player/src/wasapi_exclusive.rs |
| 15 | 924 | crates/auris-web/src/recorder.rs |
| 16 | 920 | crates/auris-web/src/multiroom.rs |
| 17 | 895 | crates/auris-updater/src/lib.rs |
| 18 | 880 | crates/auris-sources/src/jamendo.rs |
| 19 | 846 | ui/src/App.tsx |
| 20 | 778 | crates/auris-web/src/downloads.rs |
| 21 | 762 | crates/auris-web/src/mpd.rs |
| 22 | 722 | crates/auris-web/src/radios.rs |
| 23 | 709 | crates/auris/src/app.rs |
| 24 | 703 | crates/auris-sources/src/manager.rs |
| 25 | 696 | crates/auris-player/src/ffmpeg.rs |

Suivants (19) : cast/protocol.rs 692, smb.rs 689, lastfm.rs 687, wasapi_dop.rs 683,
decoder.rs 683, ripcd.rs 670, subsonic.rs 640, Sources.tsx 625, search_semantic.rs 624,
mixer.rs 621, tests/api_transfer.rs 610, packs/mod.rs 609, spotify.rs 575, Library.tsx 570,
volumio_v1.rs 556, upnp.rs 545, youtube.rs 537, podcasts.rs 535, tests/api.rs 516.

Écart avec la mesure de la session précédente (47 fichiers, Settings.tsx 1774) :
périmètre différent (fichiers suivis seulement, crates/ + ui/src). Les lignes
comptent les tests `#[cfg(test)]` en fin de fichier : une partie des
dépassements est du test, pas de la logique.

## 4. Dépendances inutilisées — `cargo machete --with-metadata`

15 dépendances signalées, **toutes vérifiées par grep** (aucune référence de
chemin `crate::` dans le crate, tests compris) :

| Crate | Dépendances inutilisées |
|---|---|
| auris-library | symphonia, thiserror |
| auris-player | async-trait, bytemuck, bytes, chrono, thiserror |
| auris-sources | bytes, futures-util, thiserror |
| auris-updater | serde (seul serde_json est utilisé), tokio |
| auris-web | rustls-pki-types (utilisé via la ré-export `rustls::pki_types`) |

Non appliqué ici : retirer une dépendance modifie `Cargo.lock` et exige
`cargo build`/`cargo test`, interdits tant que #583 n'est pas mergée.
À faire sur une branche `refactor/deps-machete` juste après.

## 5. Cibles de refactoring Rust, par priorité

Priorité = (risque réduit + gain de lisibilité) / effort, dans l'esprit WSJF.
Aucune de ces cibles ne doit précéder les correctifs de PONYTAIL_AUDIT.md.

1. **Correctifs avant découpage** — `output.rs` et `engine.rs` contiennent
   les bugs temps réel b/c de PONYTAIL_AUDIT.md : les corriger (TDD) avant
   tout déplacement de code, sinon le diff de découpage masque le correctif.
2. **`auris-web/src/lib.rs` (3 940 l.)** — routeur + état + handlers inline.
   Découpe par domaine : chaque groupe de routes rejoint le module qui porte
   déjà son domaine (`.merge(x::router())`, motif déjà utilisé pour
   volumio_v1, signal_path, camilla). Gain : le plus gros fichier, zéro
   changement de comportement, vérifiable par les tests d'intégration
   `crates/auris-web/tests/`.
3. **Retrait des 15 dépendances machete** — mécanique, -15 lignes de
   Cargo.toml, compile plus vite. Après #583.
4. **Visibilité `pub` → `pub(crate)`** — 501 éléments `pub` ne sont
   référencés par aucun autre crate (heuristique par nom, sous-estimée) :
   auris-web 322/407, auris-player 66/160, auris-sources 48/161,
   auris-core 30/132, auris 23/27 (binaire : `pub` n'y a aucun effet).
   Méthode sûre, appuyée sur le compilateur et non sur un grep : passer les
   `pub mod` non utilisés hors crate en `mod`, activer le lint rustc
   `unreachable_pub` dans `[workspace.lints]`, laisser `dead_code` révéler
   le code mort. auris-web d'abord (le plus gros gain).
5. **`auris-player/src/engine.rs` (2 421 l.)** — machine d'état du lecteur :
   séparer file d'attente / démarrage de piste et transitions / position et
   détection de blocage. Après le correctif c (position).
6. **`auris-library/src/lib.rs` (1 963 l.)** — scan, index sled et
   recherche dans un même fichier : trois modules.
7. **`tidal.rs` / `qobuz.rs` (1 849 / 1 704 l.)** — client HTTP de l'API et
   mapping vers les modèles `auris-core` mélangés ; découper client / mapping.
8. **Services métier hébergés par auris-web** — downloads, podcasts, radios,
   multiroom, recorder, ripcd, bluetooth, cast (~8 000 l.). Ne pas les
   déplacer en masse : appliquer la règle « nouveau code métier hors de
   auris-web » et déplacer un service quand une PR le touche déjà.

### Modèles dupliqués hors de auris-core

Bonne nouvelle : aucun modèle de domaine (Track, Album, PlayerState) n'est
redéfini hors de auris-core. Seuls doublons trouvés (struct/enum de même nom
dans deux crates) :

- `CachedCatalog` + `now_secs`, `to_hex`, `verify_sha256` copiés entre
  `auris-plugins/src/catalog/mod.rs` et `auris-web/src/packs/catalog.rs`
  (catalogue de plugins vs catalogue de thèmes) : les 3 fonctions vont dans
  auris-core (qui a déjà `crc32`, `ZipWriter`), le reste diffère.
- `Command` (auris vs auris-player), `Inner`, `Shared` : homonymes sans
  rapport, rien à faire.

### Couches Cargo (projection `auris-cargo-workspace`)

La projection marque 3 arêtes `layering=violation` avec les couches
demandées (sources, library, player au même niveau 1) :
`auris-library → auris-player` (pour `probe_meta_with_path` seul),
`auris-library → auris-sources`, `auris-player → auris-sources`.
`player → sources` est voulu (le lecteur ouvre les flux via SourcesManager) :
soit les couches réelles sont core 0 / sources 1 / player 2 / library 3,
soit `probe_meta_with_path` descend dans un crate plus bas. Décision à prendre
avant d'écrire une règle `projections` bloquante.

## 6. UI — knip

`npx knip` (6.56) sans config : 5 fichiers « inutilisés », 25 dépendances
« non listées », 62 exports « inutilisés ». Après vérification dans tout
l'arbre (stories, e2e, mock, workflows, docs) :

- 5 fichiers : faux positifs (`dist/` suivi par git, `public/sw.js`
  enregistré au runtime par `main.tsx`, `e2e/screenshots.mjs` et
  `scripts/screenshots.mjs` lancés par `pr-screenshots.yml` et la doc).
- `@storybook/react` : importé par les stories, fourni par
  `@storybook/react-vite` (transitif). Ignoré dans `ui/knip.json`.
- 60 exports sur 62 sont utilisés dans leur propre fichier : seul le mot
  `export` est en trop, aucun code mort → `ignoreExportsUsedInFile`.
- Code mort réel : `getLocale()` + la variable `currentLocale` qu'elle seule
  lisait (`ui/src/i18n.ts`), et l'export inutile de `ListenStats`
  (`ui/src/views/Home.tsx`). Supprimés dans cette branche.

`ui/knip.json` rend `npx knip` vert et exploitable comme garde-fou.
