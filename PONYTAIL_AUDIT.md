# PONYTAIL_AUDIT.md — audit qualité de crates/* et ui/src (2026-12-15, base 87a380f)

Rapport en lecture seule (`/ponytail-audit`). Mesures et cibles de découpage :
[AUDIT_REPORT.md](AUDIT_REPORT.md). Chaque correctif « Must fix » part sur sa
propre branche `fix/<scope>`, en TDD, après le merge de #583.

**Ce que fait le dépôt :** Auris est un lecteur audio réseau (alternative à
Volumio) : un binaire Rust lit la musique locale, NAS et streaming, la joue
bit-perfect sur un DAC (cpal/WASAPI, DSD via DoP) et sert une UI React plus
des API REST, Subsonic et MPD sur le réseau local.

**Charge supposée :** un foyer : un serveur (PC ou Raspberry Pi), quelques
clients (navigateurs, apps Subsonic/MPD) en même temps, une lecture à la fois
par sortie. Le risque principal n'est pas le volume mais la **perte de
configuration** et les **coupures audio**.

## Must fix

1. **Un config.toml tronqué efface sources et tokens** (`crates/auris/src/config.rs:88-154`, `crates/auris/src/app.rs:187-228`)
   - **Ce que c'est :** `config.toml` garde sources, réglages, sortie audio et identifiants. Chaque changement via l'API (sources, réglages, DAC, mode exclusif) fait `AppConfig::load()` puis `save()`.
   - **Problème :** `save()` écrit en place (`std::fs::write`). Une coupure de courant pendant l'écriture laisse un fichier tronqué. Au démarrage suivant, `load()` n'arrive pas à le lire, prend la config par défaut, et la première sauvegarde écrase tout : sources NAS, client_id, mots de passe SMB. Deux autres défauts sur le même chemin : `load()` applique les variables `AURIS_PORT`/`AURIS_HOST`/`AURIS_DEVICE`… et `save()` les écrit ensuite dans le fichier (une surcharge temporaire devient permanente) ; deux requêtes simultanées font load-modifier-save en parallèle et l'une perd sa modification.
   - **Correctif :** une fonction `write_atomic(path, bytes)` dans auris-core (fichier temporaire + `rename`, copie de `auris-sources/src/oauth/mod.rs:239-256`) ; `load()` renvoie une erreur quand le fichier existe mais ne se lit pas, et les sinks ne sauvegardent jamais dans ce cas ; les surcharges d'environnement s'appliquent après le chargement, dans une copie qui n'est pas sauvegardée ; un `Mutex` partagé autour du load-modify-save des 4 sinks.
   - **Si on ne fait rien :** une coupure au mauvais moment remet Auris à zéro sans prévenir, et l'utilisateur ressaisit toutes ses sources.

2. **Même écriture non atomique pour radios, podcasts, multiroom, téléchargements** (`crates/auris-web/src/radios.rs:74-91`, `podcasts.rs:76-90`, `multiroom.rs:220,255`, `downloads.rs:105,533`)
   - **Ce que c'est :** favoris radio, abonnements podcasts, groupes multiroom et file de téléchargements sont des fichiers JSON du dossier de données.
   - **Problème :** `load_favorites` / `load_subs` renvoient une liste vide si le JSON est invalide (`unwrap_or_default`), et la sauvegarde suivante écrase le fichier. downloads.rs ignore même l'erreur d'écriture (`let _ =`).
   - **Correctif :** réutiliser le `write_atomic` du point 1 (5 appels) ; sur JSON invalide, renommer le fichier en `.corrupt` avant de repartir de zéro, au lieu de l'écraser.
   - **Si on ne fait rien :** les favoris et abonnements disparaissent après un arrêt brutal.

3. **N'importe quel site web visité peut piloter Auris et lister les dossiers du PC** (`crates/auris-web/src/lib.rs:822`, `crates/auris-web/src/auth.rs:90-93`)
   - **Ce que c'est :** CORS (« Cross-Origin Resource Sharing ») dit au navigateur quels autres sites ont le droit de lire les réponses de l'API. L'UI est servie par le binaire lui-même, donc elle n'a besoin d'aucun CORS.
   - **Problème :** `CorsLayer::permissive()` autorise tous les sites, et sans token configuré (le défaut) `presented_token` laisse tout passer. Une page web ouverte sur le même réseau peut lire `/api/fs/browse?path=/` (arborescence complète du disque), la bibliothèque, l'historique, et lancer des actions. Même sans CORS, un formulaire HTML caché peut envoyer `POST /api/system/shutdown` (requête « simple », sans pré-vérification du navigateur). docs/en/SPECIFICATIONS.md:96 prévoyait de resserrer CORS « quand l'auth arrive » ; l'auth est arrivée, pas le resserrement.
   - **Correctif :** supprimer la ligne `.layer(CorsLayer::permissive())` (et l'import) ; ajouter dans `require_auth` un refus 403 quand l'en-tête `Origin` est présent et ne correspond pas à `Host`. Tester : requête avec `Origin: https://evil.example` → 403, sans `Origin` → 200.
   - **Si on ne fait rien :** une publicité ou un site piégé peut éteindre le Pi, changer la lecture ou exfiltrer la liste des fichiers du PC.

4. **Le callback audio peut bloquer, paniquer et allouer** (`crates/auris-player/src/output.rs:74-75,123,163-169`, `crates/auris-player/src/eq.rs:177-186`)
   - **Ce que c'est :** `render_samples` remplit le tampon de la carte son, appelé par cpal (ou le worker WASAPI exclusif) toutes les quelques millisecondes. S'il est en retard, on entend un craquement.
   - **Problème :** il prend `eq.read().unwrap()` et `karaoke.read().unwrap()` : si un réglage EQ tient le verrou en écriture, le thread audio attend ; si un thread a paniqué en tenant le verrou, le callback panique et le son s'arrête. À chaque changement d'EQ, `EqProcessor::process` recrée la chaîne de filtres (allocation) dans ce thread. En mode « Jouer ici », chaque callback alloue un `Vec<f32>` neuf. Et le test « EQ plat ? » parcourt toutes les bandes à chaque échantillon.
   - **Correctif :** `try_read()` et, si le verrou est pris, garder la config du callback précédent (copie locale dans l'état du worker) ; construire la chaîne EQ hors du thread audio (l'engine la publie, le callback l'échange) ; calculer « EQ plat » une fois par changement de version ; réutiliser un tampon pour « Jouer ici ».
   - **Si on ne fait rien :** clics et coupures en bougeant l'EQ sur un Pi chargé, et lecture morte après une panique ailleurs.

5. **Une source bloquée n'est jamais détectée, et la position avance dans le vide** (`crates/auris-player/src/output.rs:89-96`, `crates/auris-player/src/engine.rs:842-871`)
   - **Ce que c'est :** `frames_out` compte les trames jouées ; il sert à la position affichée et à `check_playback_stall`, qui prévient après 15 s sans nouvelle trame (« NAS ou réseau bloqué »).
   - **Problème :** sur un manque de données (underrun), le callback remplit de silence et ajoute à `frames_written` **toute** la taille du tampon, y compris les trames déjà écrites avant le manque. Le silence compte comme de la lecture : `frames_out` monte toujours, l'alerte de blocage ne part jamais, et la position affichée avance alors que rien ne joue (puis dépasse la vraie position).
   - **Correctif :** sur underrun, remplir de silence sans rien ajouter à `frames_written`. Une ligne supprimée, plus un test unitaire : un anneau vide donne 0 trame écrite.
   - **Si on ne fait rien :** un NAS qui décroche donne un lecteur « en lecture » muet, sans message, avec une barre de progression fausse.

## Should fix

6. **346 `.read()/.write()/.lock().unwrap()` en cascade** (tous les crates, surtout auris-web et auris-player)
   - **Ce que c'est :** l'état partagé (lecteur, réglages) est protégé par des `RwLock`/`Mutex` de la std.
   - **Problème :** si un thread panique en tenant un verrou, le verrou est « empoisonné » et chaque `unwrap()` suivant panique aussi : une panique unique rend toute l'API en erreur 500 jusqu'au redémarrage.
   - **Correctif :** le motif `unwrap_or_else(|e| e.into_inner())` existe déjà (`ffmpeg.rs:78`, `auris-web/src/lib.rs:2416`) : l'appliquer d'abord aux verrous du thread audio et de `PlayerState`, sans nouvelle dépendance.
   - **Si on ne fait rien :** un bug mineur dans un handler fige toute l'application.

7. **15 dépendances Cargo inutilisées** (`crates/*/Cargo.toml`)
   - **Ce que c'est :** `cargo machete`, vérifié par grep : symphonia et thiserror (library) ; async-trait, bytemuck, bytes, chrono, thiserror (player) ; bytes, futures-util, thiserror (sources) ; serde, tokio (updater) ; rustls-pki-types (web).
   - **Problème :** elles allongent la compilation et la surface d'audit (`cargo deny`) sans rien apporter. rustls-pki-types arrive avec #532 alors que le code passe par `rustls::pki_types`.
   - **Correctif :** retirer les 15 lignes, `cargo build` + `cargo test` (après #583).
   - **Si on ne fait rien :** compilation plus lente et alertes de sécurité sur du code jamais utilisé.

8. **Helpers du catalogue copiés entre plugins et thèmes** (`crates/auris-plugins/src/catalog/mod.rs:108-127,311`, `crates/auris-web/src/packs/catalog.rs:119-138,179`)
   - **Ce que c'est :** deux catalogues distants (plugins, thèmes) téléchargés, mis en cache et vérifiés par SHA-256.
   - **Problème :** `CachedCatalog`, `now_secs`, `to_hex`, `verify_sha256` sont copiés. Un correctif de vérification d'intégrité appliqué à l'un oubliera l'autre.
   - **Correctif :** déplacer `to_hex` + `verify_sha256` dans auris-core (à côté de `crc32`) et les importer des deux côtés.
   - **Si on ne fait rien :** les deux vérifications divergent ; l'une restera vulnérable.

9. **Chaîne karaoké + EQ par échantillon copiée deux fois** (`crates/auris-player/src/output.rs:105-130` et `:835-863`)
   - **Ce que c'est :** chaque échantillon passe par la réduction de voix (karaoké) puis l'EQ, dans le callback DAC et dans le thread qui alimente « Jouer ici » sans DAC.
   - **Problème :** les deux copies ont déjà divergé (l'une appelle `reduce_vocals` en ligne, l'autre `karaoke_pair`, version « mono-safe » #351) et prennent toutes deux `eq.read().unwrap()`. Le correctif du point 4 devra être fait deux fois, et un futur réglage DSP n'arrivera que sur une sortie.
   - **Correctif :** une fonction `dsp_sample(v, f, c, src_channels, k_cfg, eq_proc, eq_cfg, rate) -> f32` appelée par les deux boucles ; supprimer la copie.
   - **Si on ne fait rien :** le son diffère entre le DAC et « Jouer ici » à chaque évolution DSP.

10. **`auris-web/src/lib.rs` fait 3 940 lignes** (`crates/auris-web/src/lib.rs`)
   - **Ce que c'est :** routeur, état partagé et des dizaines de handlers inline.
   - **Problème :** chaque PR touche ce fichier (conflits de merge permanents entre sessions d'agents), et le code métier s'y mélange au transport.
   - **Correctif :** déplacer chaque groupe de routes dans le module de son domaine avec `.merge(x::router())`, motif déjà utilisé (volumio_v1, signal_path, camilla). Découpe par domaine, pas par nombre de lignes. Après les correctifs 1-5.
   - **Si on ne fait rien :** conflits et revues lentes sur toutes les PR backend.

11. **501 éléments `pub` jamais utilisés hors de leur crate** (surtout auris-web : 322/407)
    - **Ce que c'est :** `pub` rend un élément visible aux autres crates ; le compilateur ne signale alors plus le code mort.
    - **Problème :** du code mort peut se cacher derrière `pub` sans warning.
    - **Correctif :** passer les `pub mod` inutiles en `mod` et activer le lint rustc `unreachable_pub` : le compilateur fait la liste, pas un grep. Puis `dead_code` montre ce qui est vraiment mort.
    - **Si on ne fait rien :** le code mort s'accumule sans qu'aucun outil le voie.

## Nice to have

12. **knip inexploitable sans config** (`ui/`) — *fait dans cette branche*
    - **Ce que c'est :** knip cherche fichiers, exports et dépendances morts côté UI.
    - **Problème :** sans config, 92 signalements dont 2 vrais : `getLocale()` (et sa variable `currentLocale`) et l'export de `ListenStats`.
    - **Correctif :** code mort supprimé ; `ui/knip.json` (5 lignes) écarte les faux positifs vérifiés. `npx knip` est maintenant vert.
    - **Si on ne fait rien :** la règle « knip avant clôture » reste toujours rouge, donc ignorée.

Laissés de côté : 3 constats mineurs (homonymes `Command`/`Inner`/`Shared`
sans rapport, `@storybook/react` importé via une dépendance transitive,
`.expect()` isolés hors chemins critiques).

**Verdict :** base saine et bien testée, mais à corriger d'abord : 1 et 2 (perte de données), puis 3 (sécurité), puis 4 et 5 (audio).

**Lean :** -≈ 50 lignes de code (copie DSP, helpers dupliqués, code mort UI), -15 dépendances possibles.

**Non vérifié :** rien n'a été compilé ni exécuté côté Rust (cargo interdit jusqu'au merge de #583) ; les correctifs proposés sont à prouver en TDD. Non lus en détail : auris-sources (tidal, qobuz, smb, upnp…), dlna_renderer, cast, wasapi_*, mixer, l'UI hors i18n/App/Home. Test matériel DAC USB (PCM + DSD/DoP) et SMB/DLNA non faits.
