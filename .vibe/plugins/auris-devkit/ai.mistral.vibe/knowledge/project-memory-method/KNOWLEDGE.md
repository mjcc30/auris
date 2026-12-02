---
name: project-memory-method
description: Méthode de mémoire projet anti-amnésie (3 axes), test de récupération reproductible et test A/B de qualité session fraîche vs session courante. Éprouvée sur le projet Auris (2/2 tests de récupération identiques, A/B gagné par la session fraîche).
display_name: Méthode mémoire projet
icon: brain
---

# Méthode mémoire projet (anti-amnésie)

Objectif : n'importe quelle session (agent, LLM, humain), même complètement
nouvelle, doit pouvoir comprendre le projet, retrouver les intentions de son
propriétaire, connaître les décisions techniques et reprendre le travail sans
réinventer le projet.

## Les 3 axes

| Axe | Quoi | Où |
|---|---|---|
| Court terme | État courant + recette de reprise | `HANDOFF.md` (racine), `AGENTS.md` — lus en premier, HANDOFF mis à jour en dernier à chaque session |
| Moyen terme | Index de recherche (docs + issues + PRs + commits), graphe de connaissances, log de session | `.vibe/memory/` (gitignoré, local-only, jamais pushé) + outils `.vibe/tools/` (versionnés) + backup hors dépôt |
| Long terme | Plusieurs modèles/agents qui partagent la connaissance via le dépôt versionné | skills/agents/hooks du plugin devkit, ADR dans `docs/en/adr/`, tests de récupération |

## Règles

- Décision structurante → ADR (`docs/en/adr/`) + référence dans une issue.
- Fin de session → `log_session.py` + mise à jour de `HANDOFF.md` + backup mémoire.
- Aucun secret dans git ni dans la mémoire, même chiffré (historique éternel).
- Le hook `session_start` du plugin injecte automatiquement l'état (HANDOFF.md)
  dans chaque nouvelle session.

## Test de récupération (à rejouer souvent)

Spawner l'agent `auris-devkit:recovery-test` (aucun contexte hérité) avec son
prompt intégré, ou ouvrir une nouvelle conversation et demander sans aide :
retrouver (1) le projet en 3 phrases, (2) l'état courant, (3) 3 décisions
techniques, (4) la prochaine tâche — en citant les fichiers lus.

Succès = les 4 points retrouvés, sources citées. Comparer au run précédent :
2 runs identiques = reproductible. Consigner le résultat dans
`.vibe/memory/session-log.md`.

## Test A/B de qualité (session fraîche vs session courante)

Donner la même tâche réelle du backlog à (a) un agent frais sans contexte et
(b) la session courante : comparer périmètre, tests écrits, vérifications
exécutées. Sur Auris (#216, tranche a11y PlayerBar), la session fraîche a
produit un résultat strictement plus large et mieux testé — la connaissance
encodée dans le dépôt suffit à égaler/dépasser la session d'origine.

## Limites honnêtes

Les raisonnements jamais écrits ne sont pas rejouables. Ce qui est rejouable :
état, décisions, conventions, procédures, backlog — tout ce qui fait la qualité
du code.
