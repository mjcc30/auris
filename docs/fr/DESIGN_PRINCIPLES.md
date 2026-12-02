# Principes de design — Auris

Ce document traduit la [charte graphique](CHARTE_GRAPHIQUE.md) en règles
opérationnelles d'UX/UI. Il s'appuie sur les jeux de principes éprouvés
recensés sur [principles.design](https://principles.design/examples/)
(236 jeux, 1661 principes) — retenus pour Auris : **Dieter Rams** (« less
but better »), **Amber Case** (Calm Technology), **Golden Krishna** (No UI),
**Natalia Rozycka** (systèmes pour utilisateurs experts), **John Maeda**
(lois de la simplicité), **Apple** (Human Interface Guidelines) et
**Spotify** (notre inspiration directe Volumio-Nova/Spotify).

Chaque principe est énoncé, traduit en règle UI concrète, illustré par un
exemple de l'application (Accueil, Parcourir, barre de lecture, Sources) et
attribué à sa source. Ne pas copier-coller les sources : elles sont réécrites
pour Auris (bit-perfect, local-first, AGPL — voir MANIFESTO).

Toute nouvelle fonctionnalité UI doit passer en revue contre cette liste
(dans la description de la PR). Les composants canoniques vivent dans
Storybook (`npm run storybook` dans `ui/`) : c'est la source de vérité
visuelle, à côté des design tokens de la charte graphique.

## 1. Moins, mais mieux (Rams)

Éliminer l'accessoire, ne garder que l'essentiel. Un écran met en avant
**un** bouton d'action principal ; lancer un morceau prend **un clic** depuis
n'importe quel écran.

- Faire : dans la barre de lecture, seul lecture/pause est plein et accentué ;
  aléatoire/répéter sont des boutons fantômes ; clic sur une piste = lecture
  immédiate + toast.
- Ne pas faire : deux boutons primaires de même poids sur le même écran, ou une
  confirmation avant chaque lecture.
- Source : Dieter Rams, *Ten Principles of Good Design* (« Weniger, aber
  besser »).

## 2. Technologie calme (Calm Technology)

Le lecteur doit **disparaître pendant l'écoute** : l'information essentielle
passe en périphérie de l'attention (toast, pastille, badge), pas en plein
centre sous forme de modale.

- Faire : toast « Ajouté à la file », pastilles verte/orange/rouge sur les
  sources avec latence au survol, badge « EN DIRECT » discret sur les radios ;
  le mode « Calme » du lecteur (#214) pousse ce principe plus loin.
- Ne pas faire : une modale ou un spinner bloquant pour une action que l'on
  peut annuler, ou un écran d'erreur pleine page sans action proposée.
- Source : Amber Case & Eric Bergman, *Principles of Calm Technology*.

## 3. Pas d'UI inutile (No UI)

L'interface disparaît devant l'action : on agit directement sur le contenu
plutôt que de passer par des boîtes de dialogue. La confirmation n'intervient
que quand l'action est **irréversible**.

- Faire : « Vider la file », « Supprimer le fichier » (#208) et l'arrêt d'un
  enregistrement demandent une confirmation explicite ; tout le reste
  s'exécute immédiatement avec feedback.
- Ne pas faire : demander « Êtes-vous sûr ? » avant une lecture, ou masquer
  le résultat d'une action derrière un clic supplémentaire.
- Source : Golden Krishna, *The Best Interface Is No Interface*.

## 4. Conçu pour des utilisateurs experts

Nos utilisateurs sont des audiophiles : clavier complet (Espace, ←/→ ±10 s,
↑/↓ volume, M muet — #176), API REST ouverte, serveur MPD sur 6600, réglages
avancés accessibles sans être enfouis, aucun garde-fou infantilisant.

- Faire : raccourcis clavier documentés, `/api/*` stable, Réglages rangés par
  compétence (basiques visibles, experts à un clic — divulgation progressive,
  #215), sources HS expliquées au survol (#170).
- Ne pas faire : un assistant pas-à-pas qui bloque l'usage avancé, ou enfouir
  le réglage de sortie bit-perfect à trois niveaux de profondeur.
- Source : Natalia Rozycka, *Principles for Designing Systems for Expert
  Users*.

## 5. Clarté, profondeur, authenticité (Apple HIG)

Un seul `h1` par vue, des `h2` de section ; la profondeur vient du contenu
(Cover Flow, arborescence avec fil d'Ariane), pas du chrome ; les métadonnées
qualité (FLAC 24/96, DSD, débit) informent en badges discrets, jamais en
colonne de specs.

- Faire : Accueil = « Écoutés récemment » puis Cover Flow puis « Vos sources »
  (#172) ; fil `musique local / Enregistrements radio / 24-7 Psychedelic Rock`
  visible en permanence dans Parcourir ; badge `24/96` à côté du titre.
- Ne pas faire : aplatir les sections au même niveau typographique, ou une
  liste de pistes surchargée de specs techniques.
- Source : Apple, *Human Interface Guidelines* (clarté, déférence, profondeur).

## 6. Les lois de la simplicité (Maeda)

Supprimer, masquer, organiser : la complexité existe mais reste à un clic,
jamais affichée en permanence.

- Faire : réglages avancés (plugins, multiroom, DSP karaoké #119, Automix
  #121, Flow #120) rangés dans Réglages façon « Obsidian » ; états vides
  explicatifs avec CTA (« Dossier vide. » + bouton d'ajout de source).
- Ne pas faire : un écran d'accueil surchargé, ou un réglage expert introuvable.
- Source : John Maeda, *The Laws of Simplicity*.

## 7. Accessibilité AAA par défaut

Contraste WCAG AAA sur le fond (couples texte/fond > 7:1, cf. charte),
cibles tactiles ≥ 44 px, navigation clavier complète, `aria-label` sur chaque
contrôle iconique, `title` descriptif au survol, `prefers-reduced-motion`
respecté. Audit pre-v1 tracé en #216.

- Faire : chaque bouton icône de la barre de lecture a un `title` explicite et
  un `aria-label` ; le slider de progression a `aria-label="Progression"`.
- Ne pas faire : un contrôle disponible uniquement à la souris, ou un contraste
  insuffisant sur du texte secondaire.
- Source : heuristiques de Jakob Nielsen + WCAG 2.1 niveau AAA.

## 8. Cohérence par les tokens, pas par la copie

Toutes les couleurs, espacements, rayons et **la barre de scroll** (#207)
viennent des variables CSS (`--bg`, `--surface`, `--accent`, …) définies dans
la charte graphique et exposées dans Storybook (`Tokens.mdx`). Un nouveau
composant ne réinvente pas une couleur.

- Faire : un composant emprunte `--surface-high` pour son survol,
  `var(--accent)` pour son état actif et sa scrollbar.
- Ne pas faire : une valeur hex en dur dans un composant, ou deux pastilles
  « santé » de tailles différentes selon les écrans.
- Source : Spotify Design Principles (design system cohérent, composants
  partagés — Storybook joue ce rôle).

## 9. Protéger l'irréversible

Suppression de fichier (#208), vidage de file, arrêt d'enregistrement :
toujours une confirmation explicite, jamais un clic direct.

- Faire : « Vider la file » et « Supprimer le fichier » demandent confirmation ;
  l'enregistrement radio a un bouton dédié avec état visible (point rouge +
  durée).
- Ne pas faire : supprimer un fichier local en un clic sans « Êtes-vous sûr ? ».

## 10. Local-first, bit-perfect

Les fichiers de l'utilisateur restent sur sa machine : pas de compte requis,
pas de télémétrie, sources locales/USB/UPnP/archive.org sur le même pied.
La lecture bit-perfect est prioritaire sur le confort logiciel (pas de
resampling caché, mode de sortie visible dans le lecteur).

- Faire : le tampon de build `v<version> · <commit>` (#192) et les réglages
  système dans la sidebar rendent l'installation auditable ; `auris update`
  ne s'applique qu'aux builds installés (#206).
- Ne pas faire : forcer la création d'un compte pour écouter sa propre
  musique, ou resampler silencieusement un FLAC 24/96.
- Source : manifeste du projet (AGPL) + charte graphique « bit-perfect ».

## Audit UX v0.9

Audit des écrans principaux (Accueil, Parcourir, Lecteur) à partir des
captures `assets/screenshot-*.png` et des maquettes `assets/figma-*.png`.
Dette UX soldée : #167 (breadcrumb Parcourir), #168 (badge qualité sur tuiles),
#169 (panneau lecture sans pochette), #170 (toggle source HS), #171 (cluster
droit de la barre), #172 (section sources de l'Accueil), #176 (raccourcis
clavier), #192 (tampon de build), #206 (`auris update`), #207 (scrollbar
thémée), #208 (suppression de fichier local). Améliorations pre-v1 tracées :
#213 (ce document), #214 (mode Calme), #215 (divulgation progressive),
#216 (audit a11y), #217 (cohérence motion), #218 (langage clair).

---

Voir aussi : [charte graphique](CHARTE_GRAPHIQUE.md) (tokens et palette),
`ui/src/stories/DesignPrinciples.mdx` (version Storybook), et les captures
dans `assets/screenshot-*.png` + maquettes `assets/figma-*.png`.
