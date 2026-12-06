# Bêta testeurs — aidez à façonner Auris

Auris est en bêta (v0.9.x) : le cœur est assez stable pour une écoute quotidienne, mais il nous faut des **installations réelles sur du vrai matériel** pour repérer ce que la CI ne voit pas (DAC USB, NAS exotiques, réseaux tordus). Cette page explique comment rejoindre et comment signaler ce que vous trouvez.

## 1. Installer une build bêta

Jusqu'à la v1.0.0, la seule release publiée est la prerelease **`nightly`**, reconstruite chaque nuit depuis `main` (#201, #285) :

- **Installation en une ligne** (Linux, Raspberry Pi inclus — voir [Installer](install.md)) :

  ```bash
  curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash
  ```

- **Docker** (serveur / NAS) : `ghcr.io/mjcc30/auris:nightly` — voir [Installer → Docker](install.md).
- **Binaires standalone** (Linux / macOS / Windows) et sommes de contrôle : assets de la release [`nightly`](https://github.com/mjcc30/auris/releases/tag/nightly).

!!! warning "Nightly = cible mouvante"
    Une nightly peut régresser. Auris se met à jour automatiquement depuis les releases GitHub ; pour figer une version, désactivez la mise à jour auto (`auto_update = false` dans `config.toml`, ou le bascule dans Réglages → Système) et réinstallez l'asset exact voulu.

Vérifiez quelle build tourne : **Réglages → Système** (version + hash git), ou `auris --version`.

## 2. Tester les fonctionnalités

Parcourez [les guides des fonctionnalités](GUIDES.md) — chaque guide est un test pas à pas avec le résultat attendu. Les retours les plus précieux en ce moment : Flow, Automix, karaoké « Sing », Classipod + Cover Flow, téléchargements hors-ligne, Multiroom, UPnP/DLNA, CamillaDSP, et la lecture sur votre DAC précis (DSD/DoP compris).

## 3. Signaler un bug

Suivez [Signaler un bug](BUG_REPORTING.md) — version courte :

1. Ouvrez une issue [Bug report](https://github.com/mjcc30/auris/issues/new?template=bug_report.yml) (le formulaire pré-remplit version, OS et sortie audio).
2. Reproduisez avec les logs debug : `AURIS_LOG=debug auris serve 2>&1 | tee auris.log`, joignez l'extrait pertinent.
3. **Censurez avant d'envoyer** : retirez mots de passe, tokens, IPs personnelles et chemins utilisateur des logs et captures. Un rapport qui divulgue un identifiant est fermé et l'identifiant doit être révoqué.

Les demandes de fonctionnalités et les idées vont dans les [Discussions](https://github.com/mjcc30/auris/discussions) plutôt que dans les issues.

## 4. À quoi s'attendre

- Le kanban est public : [tableau de projet](https://github.com/users/mjcc30/projects/2) — les nouvelles issues y sont triées (`prio/p1` d'abord).
- Les builds nightly tombent chaque nuit ; la [roadmap](ROADMAP.md) annonce la suite.
- Les corrections de bugs signalés arrivent d'habitude dans la ou les nightly suivantes — surveillez les notes de la release [nightly](https://github.com/mjcc30/auris/releases/tag/nightly).

Merci de tester — chaque rapport rend la prochaine build meilleure.
