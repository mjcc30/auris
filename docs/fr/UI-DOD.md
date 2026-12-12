# DoD des PR UI — couche humaine : heuristiques Nielsen + SUS (#482)

Le [score UX/UI/DX ratcheté en CI](UXDX-SCORE.md) mesure ce qui est
automatisable (axe, Web Vitals, coverage, diff visuel, bundle). Il ne mesure
pas « l'utilisateur ne doit pas réfléchir ». Cette couche humaine est
formalisée ici — documentée, reproductible, mais **délibérément hors score
CI** : un score SUS ou heuristique n'a de sens que sur plusieurs PR, avec des
humains, jamais comme un chiffre de gate automatique.

## Périmètre

Toute PR touchant `ui/` (composant, vue, style, i18n visible) doit remplir la
revue heuristique ci-dessous **par vue modifiée**, dans le corps de la PR.

## 1. Revue heuristique (Nielsen, 10 heuristiques) — par vue modifiée

Template à copier-coller depuis [`templates/heuristic-review.md`](templates/heuristic-review.md)
: pour chaque vue modifiée, les 10 heuristiques de Nielsen sont passées en
revue, chaque violation constatée reçoit une **sévérité 0–4** (échelle Nielsen)
et un **lien vers la capture** avant/après (branche `pr-screenshots`, voir
[UI-REVIEW.md](UI-REVIEW.md)) :

| Sévérité | Signification | Conséquence |
| --- | --- | --- |
| 0 | pas un problème d'utilisabilité | rien |
| 1 | cosmétique | peut attendre |
| 2 | mineur | à corriger si temps disponible |
| 3 | majeur | doit être corrigé dans la PR |
| 4 | catastrophe | **bloque la PR** si non justifiée |

**Règle de blocage** : une violation de sévérité 4 non justifiée bloque la PR
(gate humain mjcc30 — le même gate que la validation des captures,
[AGENTS.md](https://github.com/mjcc30/auris/blob/main/AGENTS.md) workflow 5).
Une sévérité 4 justifiée (contrainte technique documentée, design validé)
doit porter la justification écrite dans le tableau de revue.

## 2. SUS (System Usability Scale) — template + méthode de collecte

Après une session utilisateur sur les vues modifiées, le SUS standard
(10 questions, échelle 1–5) produit un score /100 :

- questions impaires (1, 3, 5, 7, 9) : contribution = réponse − 1 ;
- questions pair (2, 4, 6, 8, 10) : contribution = 5 − réponse ;
- score SUS = somme des contributions × 2,5 (0–100).

**Méthode de collecte** (template dans
[`templates/heuristic-review.md`](templates/heuristic-review.md), section SUS) :

1. 5 à 8 testeurs, profil utilisateur du produit (écoute de musique sur NAS /
   radios / cloud).
2. 3 à 5 tâches scénarisées couvrant **uniquement les vues modifiées** par la
   PR (ex. « trouver et lire un album FLAC depuis le NAS »).
3. Session modérée ou enregistrée (captures d'écran + vidéo), puis SUS rempli
   en fin de session, hors présence du modérateur.
4. Le résultat (score + lien vers le compte rendu de session) est rapporté dans
   l'**historique SUS** ci-dessous — jamais dans le score CI.

### Historique des scores SUS (tendance)

| Date | PR | Vues modifiées | n testeurs | Score SUS /100 | Compte rendu |
| --- | --- | --- | --- | --- | --- |
| — | — | aucun score collecté à ce jour | — | — | — |

Règle de lecture : un score SUS < 68 est « sous la moyenne » (Bangor et al.) ;
la tendance se lit sur plusieurs PR, jamais PR par PR.

## Liens

- [Score UX/UI/DX (ratchet CI)](UXDX-SCORE.md) — la couche automatisable.
- [Revue visuelle des PR UI](UI-REVIEW.md) — captures avant/après hébergées
  (Actions + branche `pr-screenshots`, zéro serveur neuf).
- [AGENTS.md](https://github.com/mjcc30/auris/blob/main/AGENTS.md) — workflow
  PR, gate humain mjcc30 pour les PR `ui/`.
