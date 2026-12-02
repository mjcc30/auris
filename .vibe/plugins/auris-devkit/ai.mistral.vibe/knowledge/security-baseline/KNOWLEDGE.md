---
name: security-baseline
description: Baseline sécurité pour tout projet versionné avec un agent IA : aucun secret dans git (même chiffré), hooks pre-commit/pre-push anti-fuite, secrets hors dépôt, procédure en cas de fuite. Complétée par le plugin vibe-security (méthode de review : sources, sinks, authz…).
display_name: Baseline sécurité
icon: shield
---

# Baseline sécurité

## Règle absolue

**Aucun secret dans git, même chiffré.** L'historique git est éternel : un
clone ultérieur retrouverait la donnée si le chiffrement casse. Les secrets
vivent hors du dépôt :

- variables d'environnement / `~/.vibe/.env` (jamais lu ni affiché par l'agent) ;
- GitHub Secrets / CI/CD secrets ;
- gestionnaire externe (SOPS + KMS, Vault…), jamais le dépôt.

## Défenses en couches

1. **Hooks git locaux** (`.githooks/`, activés via
   `git config core.hooksPath .githooks`) : pre-commit bloque les patterns de
   secrets (préfixes de tokens type glpat/ghp/gho/github_pat, clés privées,
   AKIA…, `token = …`), les noms de fichiers sensibles, les artefacts de build,
   les fichiers > 5 Mo ; commit-msg impose le commit conventionnel ; pre-push
   rescane.
2. **CI bloquante** : semgrep (secrets), CodeQL, audit dépendances
   (cargo audit/deny, npm audit), lint des commits (cocogitto).
3. **Mémoire projet** (`.vibe/memory/`) : gitignorée, jamais pushée, backup hors
   dépôt — un PAT n'y entre jamais.
4. **Plugin vibe-security** (activé côté utilisateur) : knowledge de méthode de
   review sécurité (sources/sinks/authz/inventory) à consulter avant toute PR
   touchant à l'auth, aux données utilisateur ou aux secrets.

## En cas de fuite d'un secret dans le dépôt

1. **Révoquer immédiatement** le secret chez l'émetteur (rotation), ne pas
   attendre le nettoyage.
2. Purger l'historique (BFG / git filter-repo), force-push, invalider les clones.
3. Notifier les personnes ayant cloné le dépôt.
4. Ajouter une règle de hook/CI qui aurait dû attraper la fuite ; ouvrir une
   issue post-mortem.

## Interdictions

- Ne jamais lire/afficher `.env` ou `~/.vibe/.env`.
- Ne jamais commiter de token, clé, certificat, dump de base contenant des
  données personnelles.
- Ne jamais pousser de branche contenant un secret « pour corriger après ».
