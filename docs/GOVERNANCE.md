# Gouvernance & financement — Auris

Comment le projet Auris est gouverné, financé et releasé. Fil conducteur :
**le projet doit survivre à son mainteneur**. Inspiré de principles.design —
« Principles for Independent Archives » (Luke Bacon), « 37 Signals Principles »,
« Principles of Ethical Web Development » (Adam Scott) — cf.
[DESIGN_PRINCIPLES.md](DESIGN_PRINCIPLES.md) (#213).

## Rôles

| Rôle | Peut | Comment y accéder |
|---|---|---|
| Contributeur | issues, PR, discussions | dès la première contribution |
| Contributeur régulier | revue de PR, co-rédaction des docs | cooptation par un mainteneur après plusieurs PR mergées |
| Mainteneur | merge, triage, releases, clés de signature | cooptation à l'unanimité des mainteneurs en place, consignée dans un ADR |

## Bus factor et clés de release

- Aujourd'hui : un seul mainteneur (mjcc30) détient les clés de release.
- Cible à partir de la **v1.0** : au moins **2 mainteneurs** avec les clés de
  release (compte ghcr.io, clés cosign/Sigstore, comptes des stores de
  paquets), pour que le projet continue si l'un d'eux est indisponible.
- Les clés ne sont jamais dans le dépôt ni dans une CI publique.

## Décisions

- Décisions structurantes (architecture, licence, gouvernance, financement) :
  **ADR** dans `adr/` — une ADR par décision, immuable (une nouvelle ADR
  supplante l'ancienne, on n'édite jamais une ADR passée).
- Décisions courantes : revue de PR publique.

## Procédure de release

1. CI verte sur `main` (17 check-runs ; `cocogitto` et `dependency-review` sont
   sautés sur un push `main`, c'est normal).
2. `cog check` valide les commits conventionnels.
3. Tag + changelog (cocogitto) + release notes.
4. Build des paquets (.deb/.rpm/Homebrew/winget/Inno Setup/Flatpak/Nix) et de
   l'image Docker `ghcr.io/mjcc30/auris`.
5. Signature des artefacts avec **cosign / Sigstore** (clés des mainteneurs).
6. Publication : ghcr.io, stores de paquets, images disque.

## Financement

- Canaux officiels : **Ko-fi** et **Patreon** —
  [.github/FUNDING.yml](https://github.com/mjcc30/auris/blob/main/.github/FUNDING.yml).
- Paliers publics (local gratuit / supporter / insider / pro) et prix :
  [ROADMAP.md — v1.0 et au-delà](ROADMAP.md).
- Engagement inscrit dans le
  [MANIFESTO](https://github.com/mjcc30/auris/blob/main/MANIFESTO.md)
  (principe 9) : **pas de pub, pas de tracking, pas de dark patterns — y compris
  dans les versions payantes**.

## Transparence

Issues, board kanban, ADR et PR sont publics. Aucune décision produit ne se
prend en privé. Le code de conduite est
[CODE_OF_CONDUCT.md](https://github.com/mjcc30/auris/blob/main/CODE_OF_CONDUCT.md).
