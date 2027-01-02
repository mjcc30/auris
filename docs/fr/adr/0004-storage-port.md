# ADR-0004 — Le stockage derrière un port

- Statut : accepté, SQLite est la base par défaut
- Date : 2026-12-31, modifié le 2027-01-02 (#1166)

## Contexte

La bibliothèque est stockée avec `sled`, dont les types apparaissent dans 10
fichiers d'`auris-library`. Remplacer la base oblige à modifier la bibliothèque
elle-même, et une action qui écrit à plusieurs endroits peut rester à moitié faite
après un arrêt brutal.

## Décision

Une crate à part, `auris-store`, se tient entre la bibliothèque et la base.

- **Le port** (`Store`, `View`, `Change`) contient une opération par besoin de la
  bibliothèque, avec les modèles d'`auris-core`. Aucun type d'une base dans une
  signature. Une opération sans appelant n'existe pas.
- **Un changement par action** d'une personne, ou par lot d'une analyse. Un
  `commit` qui répond `Ok` veut dire : sur le disque. Un changement abandonné avant
  ne laisse rien.
- **Une vue** est une image unique de la bibliothèque, aussi longtemps qu'on la lit.
- **L'erreur** est la nôtre (`StoreError`) : disque plein, occupé, endommagé,
  lecture seule, version plus récente. Un enregistrement endommagé est signalé,
  jamais donné comme bon.
- **Les règles de la bibliothèque** (regroupement, recherche, travail d'une
  analyse) restent dehors.
- **Une seule suite de contrat** pour tous les adaptateurs : mêmes réponses, arrêts
  brutaux, disque plein, fichier endommagé.
- La CI refuse un moteur de base dans toute autre crate (projection
  `auris-cargo-workspace`).

La bibliothèque est dans SQLite, un seul fichier `library.sqlite` : journal synchronisé à chaque commit, une connexion qui écrit et
deux qui lisent, une somme de contrôle par ligne, une vérification complète à
l'ouverture, et un fichier verrou contre un second Auris. L'adaptateur `sled`
reste pour la bibliothèque d'un Auris plus ancien, et pour un disque où SQLite ne
peut pas servir.

### La conversion

Elle a lieu au démarrage qui trouve une bibliothèque `sled` et pas de
`library.sqlite`. Rien ne la désactive : revenir à `sled` montrerait une ancienne
bibliothèque, sans les nouveaux favoris.

- **L'ancien dossier ne change jamais.** `sled` écrit dans son dossier dès qu'il
  l'ouvre : c'est une copie qui est lue. L'ancien dossier est conservé pendant deux
  versions, et verrouillé tant qu'Auris tourne : un second Auris est refusé, même
  plus ancien.
- **Tout ou rien.** Tout est fait dans `library-convert`, les données de
  l'utilisateur d'abord, puis relu et comparé. La dernière étape renomme un fichier
  complet et synchronisé. Après un arrêt à n'importe quel moment, le démarrage
  suivant recommence.
- **Pas assez de place, ou une erreur** : Auris le dit dans le journal, continue avec
  `sled` et réessaie au démarrage suivant. Il faut trois fois la taille de l'ancien
  dossier, plus 64 Mo. De même sans ancienne bibliothèque, si SQLite ne peut pas
  créer son fichier.
- **Un disque qui refuse les verrous de SQLite**, comme un partage SMB à la création
  du fichier : une seule connexion, sans ces verrous, seulement si `library.lock` est
  vraiment verrouillé, et un avertissement. Un disque sans aucun verrou : Auris reste
  sur `sled`.
- **Plusieurs enregistrements d'une même adresse** deviennent celui auquel l'adresse
  mène. Tout ce que nomment les données de l'utilisateur le suit.
- **Un enregistrement endommagé** garde son identifiant, son adresse et sa place dans
  les favoris et les playlists : l'analyse ou la lecture suivante le répare. Le
  journal dit ce qui n'a pas pu être lu, sauf quand c'est la toute fin du fichier qui
  est endommagée : `sled` la prend pour une écriture interrompue et l'abandonne sans
  rien dire, avec ou sans la conversion.
- **Une fois convertie**, la bibliothèque ne relit plus l'ancien dossier. Un Auris
  plus ancien que l'on réinstalle l'ouvre : la bibliothèque est comme avant la
  conversion, sans ce qui a changé depuis. De retour sur le nouveau, elle est comme
  il l'avait laissée, sans ce que l'ancien a changé, et un avertissement le dit. Une
  remise à zéro supprime aussi l'ancien dossier. Un `library.sqlite`
  endommagé arrête le démarrage, comme un dossier `sled` endommagé : ni bibliothèque
  vide, ni retour silencieux à l'ancienne.

## Conséquences

- + une base se remplace sans toucher à la bibliothèque
- + une action est faite entièrement ou pas du tout
- − environ 50 opérations à garder identiques dans chaque adaptateur
- − deux adaptateurs jusqu'au retrait de `sled`
- − un favori ajouté pendant une analyse prend en général environ 10 ms, mais jusqu'à
  environ 0,3 s dans une analyse typique sur la carte SD d'un Raspberry Pi (1,1 s au
  pire observé). Des points de contrôle plus petits n'y ont rien gagné : SQLite garde
  sa valeur par défaut, 1000 pages.
- Pas de port pour une autre technologie tant qu'on n'en veut pas une seconde
  implémentation.
