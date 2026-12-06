# Auris account & hosted cloud services (study — #157)

Study inspired by the Obsidian premium model (https://obsidian.md/pricing):
**the core stays free and open source (AGPL v3), the hosted services are
paid.** Nothing here is implemented yet — this document is the basis for a
GitHub Discussion before any implementation.

## 1. Product spec & license model

| Component | License / model | Price |
|---|---|---|
| Auris core (the binary, this repo) | AGPL-3.0 | free |
| Community plugins & themes (catalogs #154/#155) | AGPL-compatible, published under a free Auris account | free |
| Local backup ZIP + WebDAV (#40) | AGPL, self-hosted | free |
| **Auris Sync** (hosted, end-to-end encrypted vault) | hosted service | subscription |
| **Auris Publish** (public site from your library) | hosted service | subscription (optional scope) |
| **Catalyst** (early beta builds + roadmap votes) | insider tier | one-time or included in Sync |
| **Commercial license** (embed Auris without AGPL, for integrators) | proprietary license of the core | per seat / per device |

What stays AGPL: everything in this repository, forever. What is paid: only
the **hosted services** (Sync, Publish) and the **commercial license**.
Note: AGPL does not reach SaaS users, but the core stays AGPL anyway — the
commercial license is the only exception, sold to integrators (shops,
domotics installers) who embed Auris in a product.

## 2. Auris Sync — architecture (E2E, zero-knowledge)

Sync is the hosted version of the existing backup ZIP + WebDAV (#40), with
version history.

- **Keys stay on the client.** Each device generates an X25519 keypair
  (encryption) + Ed25519 keypair (signing), optionally sealed with a
  passphrase (Argon2id KDF). Keys never leave the device; the server is
  **zero-knowledge**.
- **Vault layout.** `config.toml`, playlists, favorites, pins, settings,
  theme settings → encrypted with [age](https://age-encryption.org) to the
  device public key, content-addressed by sha256. A signed **manifest**
  (Ed25519) lists the blobs + timestamp + device id.
- **Multi-device.** Sharing a vault = re-encrypting the manifest for the
  recipient device's public key (age supports multiple recipients). Device
  revocation = re-encrypt without that recipient + publish a revocation entry.
- **Version history.** Each sync uploads a new snapshot; the server keeps
  the last N manifests (retention policy). Conflict resolution:
  last-writer-wins per file (device id + timestamp in the signed manifest);
  per-device branches are a possible v2.
- **API sketch (server sees opaque bytes only):**
  `PUT /v1/vaults/{id}/blobs/{sha256}`, `GET /v1/vaults/{id}/manifest`,
  `GET /v1/vaults/{id}/history`, `POST /v1/vaults/{id}/sync` (delta).

## 3. Auris Publish (scoping)

Publish a public site from your library (Obsidian Publish equivalent).
V1 scope: **read-only gallery** (covers, metadata, playlists) as a static
site; **no audio hosting** in v1 (bandwidth cost) — audio stays on the user's
own storage/source. Requires an Auris account; moderation queue like the
catalogs.

## 4. Author accounts for the catalogs (#154 / #155)

Publishing a plugin or theme in the community registries
(`mjcc30/auris-plugins`, `mjcc30/auris-themes`) requires a **free Auris
account**: moderation queue, signed index (Ed25519 registry key), revocation
list. Format of `index.json` is already documented in PLUGIN_SYSTEM.md and
GUIDES.md.

## 5. Catalyst

Early access to beta builds (the updater already has a `beta` channel) +
weighted votes on the roadmap (GitHub Discussions) + an insider badge in
the UI. Price: one-time contribution or included in Sync.

## 6. UI mockups (text wireframes) — Settings → « Auris account »

```
┌─ Compte Auris ────────────────────────────────┐
│  jean@example.org          [plan: Free ▾]    │
│  Plan : Sync 5 Go · 100 versions · 1 an       │
│  [Gérer l'abonnement]  [2FA]  [Se déconnecter]│
│                                               │
│  Appareils liés (2)                           │
│  ├ RPi4 salon      dernière synchro 12:03  [×]│
│  └ PC bureau       dernière synchro hier   [×]│
│                                               │
│  Licence commerciale                          │
│  [Clé de licence ____________]  [Activer]     │
└───────────────────────────────────────────────┘
```

## 7. Hosting cost estimate (Sync)

Assumptions: average vault 5 MB (config + playlists + favorites + covers),
10 000 users, 30 versions retained, one sync/day, delta uploads.

- Storage: 10 000 × 5 MB × 30 ≈ **1.5 TB** → Backblaze B2 (~$6/TB/month)
  ≈ **$9/month**; at 100 000 users ≈ $90/month.
- Bandwidth: delta syncs only, negligible (< 1 TB/month at 10k users).
- Compute/CDN: a small VPS + object storage, < $20/month.
- **Total ≈ $30/month at 10k users.** At €4.99/month per Sync subscription,
  break-even ≈ 6 paying users; realistically target a few % conversion.

Suggested tiers: **Free** (100 MB, 5 versions, no history) · **Sync**
€4.99/mo (5 GB, 100 versions, 1-year history) · **Publish** +€2/mo ·
**Catalyst** one-time €25 (or included in Sync).

## 8. Open questions for the discussion

1. Pricing and tiers — is €4.99/mo right, is the Free tier generous enough?
2. Hosting: EU-only (GDPR), which provider (Hetzner + B2? OVH?)?
3. Does Publish ever host audio, or always delegate to the user's storage?
4. Commercial license enforcement: license key signed offline vs honor system?
5. Account identifier: email + magic link, or OAuth (GitHub/Google)?
