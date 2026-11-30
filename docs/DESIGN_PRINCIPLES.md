# Principes de design — Auris

Ce document traduit la [charte graphique](CHARTE_GRAPHIQUE.md) en règles
opérationnelles d'UX/UI. Il s'inspire des pratiques documentées sur
[principles.design](https://principles.design/examples/) et de l'approche
centrée utilisateur d'Airbnb (étude de cas Medium « Design Bootcamp »).
Chaque principe est illustré par un exemple concret tiré de l'application
(Accueil, Parcourir, barre de lecture, Sources) : ce qui est fait, et ce
qu'il ne faut pas faire.

Toute nouvelle fonctionnalité UI doit passer en revue contre cette liste
(dans la description de la PR). Les composants canoniques vivent dans
Storybook (`npm run storybook` dans `ui/`) : c'est la source de vérité
visuelle, à côté des design tokens de la charte graphique.

## 1. Une seule action primaire par vue

Chaque écran met en avant **un** bouton d'action principal (lecture,
ajout), mis en évidence par la couleur d'accent. Tout le reste est
secondaire.

- Faire : dans la barre de lecture, seul le bouton lecture/pause est plein
  et accentué ; aléatoire/répéter sont des boutons fantômes.
- Ne pas faire : deux boutons primaires de même poids visuel sur le même
  écran (l'utilisateur ne sait plus quoi cliquer).

## 2. Un feedback immédiat pour chaque action

L'utilisateur doit savoir **maintenant** que sa commande a été reçue :
toast de confirmation, état visuel du bouton, pastille de santé mise à
jour.

- Faire : pastilles verte/orange/rouge sur les sources (`Sources`) avec
  latence et détail au survol ; toast « Ajouté à la file » ; état `active`
  sur les boutons de mode (aléatoire, répétition).
- Ne pas faire : une action silencieuse (ex. clic sur « lire » sans
  changement visible immédiat) ou un spinner sans texte d'attente.

## 3. La hiérarchie visuelle guide l'œil

Un seul `h1` par vue, des `h2` de section, et les rails de l'Accueil
organisés du plus récent/personnel au plus général.

- Faire : Accueil = « Écouté récemment » puis « Cover Flow » puis
  « Titres récents » ; Parcourir = grille de dossiers/pochetles en premier,
  liste de pistes ensuite.
- Ne pas faire : aplatir toutes les sections au même niveau typographique,
  ou masquer le titre de la vue courante.

## 4. Zéro friction pour la lecture

Lancer un morceau doit être possible en **un clic** depuis n'importe
quel écran (Accueil, Parcourir, Files, Résultats de recherche), et la
file d'attente montre visiblement ce qui va suivre.

- Faire : clic sur une piste = lecture immédiate + toast ; la file
  (`Queue`) liste les pistes suivantes avec leur durée.
- Ne pas faire : demander une confirmation avant chaque lecture, ou
  lancer la lecture sans ajouter la piste à la file (l'utilisateur perd
  le contexte de sa sélection).

## 5. Les états vides sont des opportunités

Un écran vide n'est pas une erreur : il explique pourquoi et propose
l'action suivante.

- Faire : « Dossier vide. » dans Parcourir quand une source ne retourne
  rien, avec le bouton d'ajout de source à proximité ; Accueil avec
  « Parcourir vos sources » quand aucun historique n'existe.
- Ne pas faire : un écran blanc/gris sans explication ni CTA.

## 6. Accessibilité AAA par défaut

Contraste WCAG AAA sur le fond (voir charte graphique : tous les couples
texte/fond > 7:1), cibles tactiles ≥ 44 px, navigation clavier complète,
`aria-label` sur chaque contrôle iconique, `title` descriptif au survol.

- Faire : chaque bouton icône de la barre de lecture a un `title` explicite
  (« Aléatoire », « Répéter », « Rechercher la sortie… ») et un `aria-label` ;
  le slider de progression a `aria-label="Progression"`.
- Ne pas faire : un contrôle disponible uniquement à la souris, ou un
  contraste insuffisant sur du texte secondaire.

## 7. Les métadonnées qualité informent sans surcharger

Format, fréquence, profondeur, débit : affichés sous forme de **badges**
discrets (hi-res doré, DSD rouge, débit dans la barre de lecture), jamais
en pleine page.

- Faire : badge `24/96` à côté du titre en cours, pastille de débit
  (`66 kbps`) dans la barre de lecture, badge « EN DIRECT » sur les radios.
- Ne pas faire : une colonne de specs techniques dans les listes de
  pistes (réservée au panneau « Lecture en cours »).

## 8. Navigation latérale stable + fil d'Ariane

La sidebar ne bouge pas de place ; dans Parcourir, le chemin courant
reste visible en permanence pour savoir où l'on est dans l'arborescence.

- Faire : rail « Toutes les sources » en racine de Parcourir, fil
  `musique / Adele — 25` au-dessus de la grille.
- Ne pas faire : perdre le contexte de navigation au changement de source,
  ou déplacer les entrées principales de la sidebar selon les écrans.

## 9. Protéger les actions destructrices ou coûteuses

Suppression, vidage de file, arrêt d'enregistrement : toujours une
confirmation explicite, jamais un clic direct.

- Faire : « Vider la file » demande confirmation ; l'enregistrement radio
  se fait via un bouton dédié avec état visible (point rouge + durée).
- Ne pas faire : supprimer une source ou vider la file en un clic sans
  « Êtes-vous sûr ? ».

## 10. Cohérence par les tokens, pas par la copie

Toutes les couleurs, espacements et rayons viennent des variables CSS
(`--bg`, `--surface`, `--accent`, …) définies dans la charte graphique et
exposées dans Storybook (`Tokens.mdx`). Un nouveau composant ne réinvente
pas une couleur.

- Faire : un composant emprunte `--surface-high` pour son survol,
  `var(--accent)` pour son état actif.
- Ne pas faire : une valeur hex en dur dans un composant, ou deux
  pastilles « santé » avec des tailles différentes selon les écrans.

## Audit UX v0.9 (issue #159)

Audit des trois écrans principaux (Accueil, Parcourir, Lecteur) à partir des
captures `assets/screenshot-*.png` et des maquettes `assets/figma-*.png`.
Dette UX tracée en tickets : #167 (breadcrumb Parcourir), #168 (badge qualité
sur tuiles audio), #169 (panneau lecture sans pochette), #170 (toggle source
HS), #171 (cluster droit de la barre de lecture), #172 (section sources de
l'Accueil).

---

Voir aussi : [charte graphique](CHARTE_GRAPHIQUE.md) (tokens et palette),
`ui/src/stories/DesignPrinciples.mdx` (version Storybook), et les captures
dans `assets/screenshot-*.png` + maquettes `assets/figma-*.png`.
