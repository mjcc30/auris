# Signaler un bug

Un bon rapport de bug = un fix rapide. Tout est guidé : ouvrez une
[issue « Bug report »](https://github.com/mjcc30/auris/issues/new?template=bug_report.yml)
(le formulaire pré-remplit ce qu'il peut), ou cliquez sur **« Signaler un bug »**
dans l'app : **Réglages → Signaler un bug** ouvre le même formulaire pré-rempli
avec la version, l'OS et la sortie audio détectés.

## Ce que le formulaire demande

| Champ | Pourquoi | Exemple |
|---|---|---|
| Que s'est-il passé ? | Le symptôme, en une phrase | « Au clic sur un morceau Opus du NAS, l'UI bloque à 0:00 » |
| Étapes pour reproduire | Pour que le fix soit vérifiable | 1. Ouvrir la bibliothèque 2. Cliquer sur « Classic Vinyl HD Opus » |
| Comportement attendu | La différence entre le bug et le normal | « Le morceau démarre » |
| Logs | Le nerf de la guerre pour diagnostiquer | voir ci-dessous |
| Version | Quelle version tourne chez vous | Réglages → Système, ou `auris --version` |
| OS / plateforme | Windows, Linux (RPi…), macOS, Docker | dropdown |
| DAC / sortie audio | Un bug de sortie dépend du device | « iBasso DC03-Pro (USB) » |
| Source | Local, NAS SMB, UPnP, HTTP, webradio… | dropdown |
| Format du fichier | Le décodeur dépend du format | « Opus 128 kbps », « FLAC 24/192 », « DSD64 » |

## Comment récupérer les logs

**Depuis l'UI** : Réglages → Journaux → « Voir les logs » (les 400 dernières
lignes du fichier de logs), copiez la partie autour du bug.

**En ligne de commande** :

```bash
AURIS_LOG=debug auris serve 2>&1 | tee auris.log
# reproduisez le bug, puis Ctrl-C ; joignez auris.log à l'issue
```

> **Censurez avant d'envoyer** : retirez mots de passe, tokens, adresses IP
> personnelles et chemins utilisateur des logs. Un rapport qui fuit un
> identifiant NAS sera fermé et il faudra le révoquer.

## Bonnes pratiques

- Cherchez d'abord dans les [issues existantes](https://github.com/mjcc30/auris/issues)
  (pas de doublon).
- Un bug = une issue. Plusieurs problèmes = plusieurs issues.
- Le plus petit extrait qui reproduit (un seul fichier, une seule action)
  vaut mieux qu'une longue description.
- Indiquez si le bug est **récent** (régression) ou présent depuis longtemps,
  et la version où il marchait encore si vous la connaissez.

## Faille de sécurité

Ne créez **pas** d'issue publique pour une vulnérabilité. Suivez
[SECURITY.md](https://github.com/mjcc30/auris/blob/main/SECURITY.md) (divulgation privée).

## Côté mainteneur : trier et corriger

- Labels : `type/bug` à la création, `status/backlog` → `status/triage` quand un
  mainteneur a assez d'infos pour le reproduire → `status/in-progress` au fix →
  `status/done` à la fusion (fermeture automatique de l'issue liée).
- Un rapport sans logs ni étapes reproductibles part en `status/triage` avec une
  demande d'infos — répondez en commentant l'issue, elle rouvre le flux.
- Les logs `AURIS_LOG=debug` + la source + le format couvrent ~90 % des
  diagnostics (décodeur, source réseau, sortie audio, moteur de lecture).
