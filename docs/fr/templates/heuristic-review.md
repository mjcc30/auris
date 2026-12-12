# Revue heuristique + SUS — template à embarquer dans le corps de la PR UI (#482)

Copier ce template dans le corps de la PR, **une section par vue modifiée**
(vue = page ou composant visible modifié par la PR). Remplir chaque ligne :
violation constatée, sévérité 0–4 (échelle Nielsen), lien vers la capture
avant/après (branche `pr-screenshots`, ex.
`https://raw.githubusercontent.com/mjcc30/auris/pr-screenshots/pr-<N>/after/<vue>.png`).

## Vue : `<nom de la vue>`

Captures : avant `<url>` / après `<url>` (PC 1440×900 + Pixel 6 Pro 412×915 +
iPad 820×1180).

| # | Heuristique de Nielsen | Violation constatée | Sévérité (0–4) | Capture | Justification (obligatoire si sévérité 4) |
| --- | --- | --- | --- | --- | --- |
| 1 | Visibilité de l'état du système | | | | |
| 2 | Correspondance système / monde réel | | | | |
| 3 | Contrôle utilisateur et liberté (undo, sortie d'erreur) | | | | |
| 4 | Cohérence et standards | | | | |
| 5 | Prévention des erreurs | | | | |
| 6 | Reconnaissance plutôt que rappel (mémoire) | | | | |
| 7 | Flexibilité et efficacité d'utilisation | | | | |
| 8 | Esthétique et design minimaliste | | | | |
| 9 | Reconnaître, diagnostiquer, récupérer les erreurs | | | | |
| 10 | Aide et documentation | | | | |

Échelle de sévérité (Nielsen) : 0 = pas un problème d'utilisabilité ;
1 = cosmétique ; 2 = mineur ; 3 = majeur (corriger dans la PR) ;
4 = catastrophe (**bloque la PR si non justifiée** — gate humain mjcc30).

## SUS — compte rendu de session

- Date : `<aaaa-mm-jj>` — PR : `<N>` — vues testées : `<liste>`
- Testeurs : `<n>` (profil : auditeur NAS / radios / cloud)
- Tâches scénarisées : `<3–5 tâches couvrant les vues modifiées>`
- Compte rendu de session (captures/vidéo) : `<url>`
- Scores individuels (1–5) puis SUS /100 :

| Q1 | Q2 | Q3 | Q4 | Q5 | Q6 | Q7 | Q8 | Q9 | Q10 | SUS /100 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| | | | | | | | | | | |

Rappel des questions SUS (échelle 1 = « pas du tout d'accord » … 5 = « tout à
fait d'accord ») :

1. Je pense que j'utiliserais ce système fréquemment.
2. Je trouve ce système inutilement complexe.
3. Je trouve ce système facile à utiliser.
4. Je pense que j'aurais besoin d'aide technique pour utiliser ce système.
5. Je trouve que les fonctions sont bien intégrées.
6. Je trouve qu'il y a trop d'incohérences dans ce système.
7. J'imagine que la plupart des gens apprendraient à utiliser ce système très rapidement.
8. Je trouve ce système très pénible à utiliser.
9. Je me suis senti très confiant en utilisant ce système.
10. J'ai dû apprendre beaucoup de choses avant de pouvoir utiliser ce système.

Calcul : contributions = (Q1−1) + (5−Q2) + (Q3−1) + (5−Q4) + (Q5−1) + (5−Q6) +
(Q7−1) + (5−Q8) + (Q9−1) + (5−Q10) ; **SUS = contributions × 2,5**.

Le score agrégé est reporté dans l'historique SUS de
[`docs/fr/UI-DOD.md`](../UI-DOD.md) — jamais dans le score CI.
