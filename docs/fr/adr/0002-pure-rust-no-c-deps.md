# ADR-0002 — Rust d'abord, du C seulement par exception

- Statut : accepté
- Date : 2026-11-24, modifié le 2026-12-31 (#1166)

## Contexte

Cibles : Raspberry Pi (aarch64, armv7), Linux, macOS, Windows. La première version
de cette décision refusait toute crate qui compile du C, car cela cassait les
compilations croisées. Deux faits ont changé depuis :

- `ring` compile du C sur chaque cible (#532), et les builds de publication
  installent un compilateur C pour chacune ;
- `sled` 0.34, la base en pur Rust, perd des changements qu'elle a confirmés, peut
  ne plus démarrer après un dommage, et n'a pas de successeur stable.

## Décision

Préférer le pur Rust. Une crate qui compile du C est permise quand tout ceci est
vrai :

- aucune crate en pur Rust ne répond au besoin ;
- sa source C vient avec la crate : rien à installer chez l'utilisateur ;
- elle se construit pour chaque cible publiée ;
- elle est dans cette liste : `ring` (TLS), SQLite (`rusqlite` avec `bundled`, dans
  `auris-store` seulement).

Toute autre demande une nouvelle décision. Ce qui ne change pas :

- TLS des sources et de la mise à jour via `native-tls`
  (SChannel/SecureTransport/OpenSSL système)
- SMB2/3 en pur Rust (`smb2`)

Règle pour toute nouvelle dépendance : vérifier son arbre de dépendances
(`cargo tree`) avant ajout.

## Conséquences

- + une base très répandue, qui garde ce qu'elle confirme (voir
  [ADR-0004](0004-storage-port.md))
- − un compilateur C par cible pour construire Auris
- − environ 1,3 Mo de plus dans le programme, et un build plus long
- − le code C est hors de la sûreté mémoire de Rust
- − TLS système = dépendance à l'OS (accepté : OS maintenus)
