# PONYTAIL_AUDIT.md — audit qualité de tout le dépôt (2026-12-15, base 87a380f)

Rapport en lecture seule (`/ponytail-audit`, 5 passes consolidées). Mesures et
cibles de découpage : [AUDIT_REPORT.md](AUDIT_REPORT.md). Chaque correctif part
sur sa propre branche `fix/<scope>`, en TDD, après le merge de #583.

**Ce que fait le dépôt :** Auris est un lecteur audio réseau (alternative à
Volumio) : un binaire Rust lit la musique locale, NAS et streaming, la joue
bit-perfect sur un DAC (cpal/WASAPI, DSD via DoP) et sert une UI React plus
des API REST, Subsonic et MPD sur le réseau local. Il se met à jour seul
depuis GitHub.

**Charge supposée :** un foyer : un serveur (PC ou Raspberry Pi), quelques
clients en même temps. Les risques principaux sont la sécurité réseau (API
ouverte par défaut), la chaîne de publication, la perte de configuration,
l'audio et le réveil.

## Must fix

1. **N'importe quelle page web peut faire exécuter du code au serveur** (`crates/auris-web/src/lib.rs:822`, `auth.rs:90-93`, `plugins/mod.rs:118-129`, `lib.rs:3473-3476`)
   - **Ce que c'est :** sans token (le défaut), l'API est ouverte, et CORS (la règle qui dit au navigateur quels sites peuvent lire l'API) accepte tout le monde.
   - **Problème :** une page visitée peut pointer `plugins.registry_url` vers son catalogue, puis installer et lancer un plugin (le sha256 vient du même catalogue). Elle peut aussi lire les secrets en clair via `GET /api/settings`, lister le disque (`/api/fs/browse`) ou éteindre la machine par un simple formulaire POST.
   - **Correctif :** supprimer `CorsLayer::permissive()` ; 403 si l'en-tête `Origin` est présent et différent de `Host` ; masquer tous les secrets dans `GET /api/settings` comme le token.
   - **Si on ne fait rien :** une pub piégée exécute du code sur la machine.

2. **Sous Windows, un nom d'appareil Spotify peut lancer une commande** (`crates/auris-web/src/spotify.rs:149-162,403-410`, `ripcd.rs:136-151,374-383`)
   - **Ce que c'est :** librespot et whipper sont lancés via `cmd /C`.
   - **Problème :** Rust n'échappe pas les arguments pour `cmd.exe` : un nom d'appareil `x&calc`, réglable via l'API, lance `calc`.
   - **Correctif :** supprimer les 4 branches `cmd /C` ; `Command::new(bin)` cherche déjà dans le PATH.
   - **Si on ne fait rien :** exécution de commande à distance sous Windows.

3. **Un merge sur main, ou une PR de fork, part chez tous les utilisateurs sans contrôle humain** (`.github/workflows/pr-screenshots.yml:26-27,44,68`, `crates/auris/src/config.rs:51,54`, `.github/workflows/nightly.yml:13-24`, `release.yml:75,447`)
   - **Ce que c'est :** l'auto-update est actif par défaut et suit le canal `nightly`, republié à chaque push sur `main` (et par cron à 04:00). `main` n'est pas protégée.
   - **Problème :** pr-screenshots laisse son token en écriture dans `.git/config` pendant que `npm ci` exécute les scripts de la PR (fork compris) : ils peuvent pousser sur `main`. Les jobs `contents: write` de release/nightly utilisent des actions tierces épinglées par tag mobile (`softprops/action-gh-release@v3`, `dtolnay/rust-toolchain@stable`) : un tag détourné (comme tj-actions) remplace les binaires. Dans les deux cas, le binaire piégé arrive chez tous au prochain contrôle.
   - **Correctif :** job de publication de nightly.yml derrière un `environment: release` à relecteur obligatoire (mjcc30), car aucune release `v*` n'existe et le canal `stable` ne recevrait rien ; `persist-credentials: false` et `npm ci --ignore-scripts` dans pr-screenshots ; épingler les actions tierces par SHA ; protéger `main`.
   - **Si on ne fait rien :** une erreur dans la chaîne CI livre du code malveillant à tous les foyers.

4. **Un config.toml tronqué efface sources et tokens** (`crates/auris/src/config.rs:88-154`, `crates/auris/src/app.rs:187-228`)
   - **Ce que c'est :** chaque changement via l'API recharge, modifie puis réécrit config.toml.
   - **Problème :** l'écriture se fait en place ; un fichier illisible fait repartir des défauts, que la sauvegarde suivante écrit sur disque. Les variables `AURIS_*` sont persistées. Deux écritures simultanées se marchent dessus.
   - **Correctif :** `write_atomic` dans auris-core (temporaire 0600 + `rename`, comme `oauth/mod.rs:240-256`) ; pas de sauvegarde après un chargement raté ; variables d'environnement hors de la copie sauvegardée ; un seul `Mutex` pour les 4 sinks.
   - **Si on ne fait rien :** remise à zéro silencieuse après une coupure de courant.

5. **Même risque pour radios, podcasts, multiroom, téléchargements** (`crates/auris-web/src/radios.rs:74-91`, `podcasts.rs:76-90`, `multiroom.rs:220,255`, `downloads.rs:105,533`)
   - **Ce que c'est :** des fichiers JSON du dossier de données.
   - **Problème :** un JSON invalide devient une liste vide, puis est écrasé ; certaines erreurs d'écriture sont ignorées (`let _ =`).
   - **Correctif :** `write_atomic` du point 4 ; sur JSON invalide, renommer en `.corrupt` au lieu d'écraser.
   - **Si on ne fait rien :** favoris et abonnements perdus après une coupure.

6. **Le réveil sonne tout de suite au lieu du lendemain matin** (`crates/auris-core/src/schedule.rs:97-107`, `crates/auris-web/src/lib.rs:887-925`)
   - **Ce que c'est :** chaque seconde, `tick` décide si le réveil « HH:MM » relance la musique.
   - **Problème :** la règle est « heure passée et pas encore sonné aujourd'hui ». Régler à 23:00 un réveil pour 07:00, ou redémarrer après 07:00 (auto-update compris), relance la lecture aussitôt. Le test `wake_se_declenche_une_fois_par_jour` fige ce comportement.
   - **Correctif :** ne sonner que dans la minute qui suit (`now >= occurrence && now < occurrence + 60`) ; corriger le test.
   - **Si on ne fait rien :** la musique démarre en pleine nuit.

7. **Le serveur MPD ignore le token et accepte des lignes sans limite** (`crates/auris-web/src/mpd.rs:24-55`)
   - **Ce que c'est :** le protocole MPD sur `0.0.0.0:6600`, actif par défaut.
   - **Problème :** avec un token configuré, MPD reste ouvert à tout le réseau ; une ligne sans fin remplit la mémoire.
   - **Correctif :** exiger `password <token>` quand un token existe ; lire via `take(64 Ko)` + `read_line`.
   - **Si on ne fait rien :** fausse sécurité, et un appareil peut faire tomber Auris.

8. **Le chemin audio temps réel peut bloquer, paniquer et allouer** (`crates/auris-player/src/output.rs:74-75,129,164-169`, `eq.rs:177-186`, `wasapi_exclusive.rs:857`)
   - **Ce que c'est :** le callback cpal et le worker WASAPI exclusif remplissent le tampon du DAC toutes les quelques millisecondes.
   - **Problème :** `RwLock::read().unwrap()` bloque ou panique ; la chaîne EQ est recréée dans ce thread ; des `Vec` sont alloués à chaque callback ou période.
   - **Correctif :** `try_read()` en gardant la valeur précédente ; chaîne EQ construite par l'engine ; tampons alloués une fois.
   - **Si on ne fait rien :** clics, et son coupé après une panique ailleurs.

9. **Une source bloquée n'est jamais détectée** (`crates/auris-player/src/output.rs:89-96`, `engine.rs:842-871`)
   - **Ce que c'est :** `frames_out` alimente la position affichée et l'alerte « lecture bloquée ».
   - **Problème :** sur underrun (manque de données), le silence compte comme joué, tout le tampon est recompté : l'alerte ne part jamais et la position dérive.
   - **Correctif :** ne rien ajouter à `frames_written` sur underrun ; test : anneau vide → 0 trame.
   - **Si on ne fait rien :** un lecteur muet qui affiche « en lecture ».

## Should fix

10. **L'auth Subsonic rejette les clients standards** (`crates/auris-web/src/subsonic.rs:262-282`)
    - **Ce que c'est :** les apps envoient `t=md5(mot de passe + s)` ou `p=enc:<hex>`.
    - **Problème :** ces valeurs sont comparées au token brut : les clients en mode token reçoivent l'erreur 40. Rien n'est testé.
    - **Correctif :** vérifier `md5(token + s)` (`md-5` déjà présent), décoder `enc:` ; tests.
    - **Si on ne fait rien :** activer la sécurité casse les apps Subsonic.

11. **Télécharger un flux en direct remplit le disque** (`crates/auris-web/src/downloads.rs:399,455-459`)
    - **Ce que c'est :** copie d'une URI jusqu'à la fin du flux.
    - **Problème :** un flux radio ne finit jamais, et la taille inconnue ne fixe aucune limite.
    - **Correctif :** refuser un job de taille inconnue, ou couper à 2 Go.
    - **Si on ne fait rien :** carte SD pleine, puis sled et la config ne peuvent plus écrire.

12. **Un appareil du réseau peut figer la boucle multiroom** (`crates/auris-web/src/multiroom.rs:322-328,347-352,405-417`)
    - **Ce que c'est :** une seule boucle émet, reçoit et sonde les horloges.
    - **Problème :** les pairs injectés sont sondés de façon bloquante, 3 s chacun : 30 fausses annonces bloquent la boucle 90 s, et cet Auris disparaît des autres.
    - **Correctif :** sonder dans un thread à part, seulement les membres d'un groupe, plafond de 64 pairs.
    - **Si on ne fait rien :** le multiroom décroche.

13. **Une panique pendant un scan bloque tous les scans suivants** (`crates/auris-library/src/lib.rs:161-203,206-266`, `crates/auris-player/src/decoder.rs:592`)
    - **Ce que c'est :** `running` passe à `true` pendant le scan.
    - **Problème :** une panique (symphonia sur un fichier corrompu) laisse `running` à `true` : « scan déjà en cours » jusqu'au redémarrage. Aucun `catch_unwind`, décodage non fuzzé.
    - **Correctif :** `catch_unwind` autour de `rt.block_on(...)` (2 endroits), puis `running = false` ; cible de fuzz sur `probe_meta_with_path`.
    - **Si on ne fait rien :** un fichier abîmé bloque toute la bibliothèque.

14. **346 `unwrap()` sur verrous paniquent en cascade** (tous les crates)
    - **Ce que c'est :** l'état partagé est protégé par des verrous de la std.
    - **Problème :** une panique empoisonne un verrou ; l'API reste en 500 jusqu'au redémarrage.
    - **Correctif :** `unwrap_or_else(|e| e.into_inner())`, déjà présent (`ffmpeg.rs:78`), d'abord pour l'audio et `PlayerState`.
    - **Si on ne fait rien :** un petit bug fige toute l'application.

15. **15 dépendances Cargo inutilisées** (`crates/*/Cargo.toml`, liste dans AUDIT_REPORT.md §4)
    - **Ce que c'est :** liste `cargo machete`, vérifiée par grep.
    - **Problème :** build plus lent, surface `cargo deny` inutile.
    - **Correctif :** retirer les 15 lignes après #583.
    - **Si on ne fait rien :** temps de CI et alertes perdus.

16. **`verify_sha256`/`to_hex` copiés trois fois** (`crates/auris-plugins/src/catalog/mod.rs:120,311`, `crates/auris-web/src/packs/catalog.rs:131,179`, `crates/auris-updater/src/lib.rs:242`)
    - **Ce que c'est :** la vérification d'intégrité des plugins, thèmes et mises à jour.
    - **Problème :** un correctif n'atteint qu'une copie.
    - **Correctif :** une seule version dans auris-core.
    - **Si on ne fait rien :** les vérifications divergent.

17. **Chaîne karaoké + EQ copiée deux fois** (`crates/auris-player/src/output.rs:105-130` et `:835-863`)
    - **Ce que c'est :** le traitement par échantillon, pour le DAC et pour « Jouer ici ».
    - **Problème :** les copies ont déjà divergé (#351) ; le correctif 8 serait à faire deux fois.
    - **Correctif :** une seule fonction `dsp_sample(...)`.
    - **Si on ne fait rien :** le son diffère entre DAC et navigateur.

18. **`auris-web/src/lib.rs` fait 3 940 lignes** (`crates/auris-web/src/lib.rs`)
    - **Ce que c'est :** routeur, état partagé et handlers inline.
    - **Problème :** chaque PR backend le touche : conflits permanents.
    - **Correctif :** `.merge(x::router())` par domaine (motif déjà utilisé), après les points 1-9.
    - **Si on ne fait rien :** revues lentes.

19. **501 éléments `pub` jamais utilisés hors de leur crate** (surtout auris-web : 322/407)
    - **Ce que c'est :** `pub` empêche le compilateur de signaler le code mort.
    - **Problème :** du code mort reste invisible.
    - **Correctif :** `pub mod` → `mod`, lint `unreachable_pub`.
    - **Si on ne fait rien :** le code mort s'accumule.

## Nice to have

20. **knip inexploitable sans config** (`ui/`) — *fait (af42f77)*
    - **Ce que c'est :** knip détecte le code mort côté UI.
    - **Problème :** 92 signalements, dont 2 vrais (`getLocale`, export `ListenStats`).
    - **Correctif :** code mort supprimé, `ui/knip.json` ajouté.
    - **Si on ne fait rien :** la règle knip serait ignorée.

Laissés de côté : 6 points mineurs ou déjà suivis : signature des mises à jour
(issue #530) ; `absolutize` d'upnp (aucun serveur réel concerné) ; garde SSRF
qui laisse passer le LAN (voulu) ; recorder radio sans limite (s'arrête à la
demande) ; polling UI (négligeable pour un foyer) ; nom fixe du fichier
temporaire de session OAuth (course théorique entre deux refresh).

Vérifiés et sains : alternance des marqueurs DoP (position absolue), refresh
Tidal (pas de rotation du refresh token), timeouts SMB, permissions de
docker.yml et memory.yml, absence d'injection HTML dans l'UI, zip et chemins
(`safe_join`), sessions, WebSockets (`Lagged`), DLNA, Cast et mDNS, crossfade,
reprise WASAPI après débranchement, updater système, garde anti-fork du runner
auto-hébergé.

**Verdict :** corriger d'abord 1, 2 et 3 ; le plus rapide est l'approbation
humaine avant publication nightly (une ligne de workflow + un réglage du dépôt).

**Lean :** -≈ 85 lignes, -15 dépendances possibles.

**Non vérifié :** rien n'a été compilé ni exécuté côté Rust (cargo interdit
jusqu'au merge de #583) ; wasapi_dop survolé (tramage seulement) ; catalogue
Tidal/Qobuz au-delà de l'auth ; packaging (brew, flatpak, umbrel, casaos,
yunohost, winget) au-delà des unités systemd ; aucun test sur matériel réel
(DAC USB, SMB, DLNA).
