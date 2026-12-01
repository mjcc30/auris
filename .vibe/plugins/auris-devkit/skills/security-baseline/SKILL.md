---
name: security-baseline
description: Load this skill before touching auth, secrets, user data, or git history in any repo: absolute rule of no secrets in git (even encrypted), where secrets live instead, the pre-commit/pre-push hooks and CI jobs that enforce it, and the incident runbook if a secret leaks (revoke first, then purge history).
---

# Baseline sécurité

## Règle absolue

**Aucun secret dans git, même chiffré.** L'historique est éternel : un clone
retrouverait la donnée si le chiffrement casse. Jamais de token, clé privée,
certificat, `.env`, dump de données personnelles dans un commit — même « pour
corriger après ».

## Où vivent les secrets

- Variables d'environnement ; `~/.vibe/.env` (jamais lu/affiché par l'agent).
- Secrets CI/CD (GitHub Secrets…).
- Gestionnaire externe (SOPS + KMS, Vault…) — hors dépôt.
- Tokens de dev locaux : fichier hors dépôt ou `/tmp`, jamais commité.

## Défenses en place (à ne pas désactiver)

- Hooks git `.githooks/` (`git config core.hooksPath .githooks`) : pre-commit
  bloque patterns de secrets (préfixes de tokens, clés privées, AKIA…,
  `token = …`), noms de fichiers sensibles, artefacts de build, fichiers > 5 Mo ;
  commit-msg conventionnel ; pre-push rescane.
- CI bloquante : semgrep secrets, CodeQL, audit dépendances, lint commits.
- `.vibe/memory/` gitignoré + backup hors dépôt : aucun secret n'y entre.
- Plugin `vibe-security` : knowledge de méthode de review (sources, sinks,
  authz, inventory) — consulter avant toute PR sensible.

## Runbook fuite de secret

1. **Révoquer/rotater immédiatement** chez l'émetteur.
2. Purger l'historique (BFG / git filter-repo), force-push, invalider les clones.
3. Notifier qui a cloné.
4. Ajouter la règle qui manquait (hook/CI) + issue post-mortem.

## Interdictions

- Ne jamais lire, afficher, éditer ou `cat` un `.env` / `~/.vibe/.env`.
- Ne jamais logger de secret (les hooks de log masquent, ne pas tenter de contourner).
- Lecture de fichiers sensibles hors workdir = approbation requise.
