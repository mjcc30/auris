# Package Yunohost — Auris

Package Yunohost « app » pour installer Auris sur un serveur Yunohost :
le binaire précompilé de la release GitHub est déployé dans `/opt/auris`, servi
par un service systemd en `127.0.0.1:3000`, exposé via le reverse proxy nginx
de Yunohost (WebSocket inclus pour le temps réel de l'UI).

## Structure

```
packaging/yunohost/
├── manifest.toml          # schéma packaging_format = 2
├── conf/nginx.conf        # reverse proxy (placeholders __DOMAIN__/__PATH__/__PORT__)
└── scripts/
    ├── _common.sh         # variables communes (final_path, data_dir, port, asset)
    ├── install            # sources + user système + systemd + nginx + permissions
    ├── remove             # nettoyage (données conservées)
    ├── upgrade            # nouvelle release
    ├── backup / restore   # /var/lib/auris + unité systemd + conf nginx
```

## Publier / tester

```bash
# dans un serveur Yunohost de test :
yunohost app install https://github.com/mjcc30/auris.git --args "domain=yunohost.local&path=/auris&is_public=false&admin=$USER"
# ou depuis ce dossier :
yunohost app install .
yunohost app upgrade auris --url https://github.com/mjcc30/auris.git
```

## ⚠️ Avant chaque release

1. Bump `version` dans `manifest.toml` (`0.1.0~ynh1` → `X.Y.Z~ynh1`).
2. Mettre à jour `url` + `sha256` de `[resources.sources.main]` (amd64 + arm64) :
   ```bash
   curl -sL https://github.com/mjcc30/auris/releases/download/vX.Y.Z/auris-x86_64-unknown-linux-gnu.tar.gz | sha256sum
   ```
3. `yunohost app check` (lint) puis test d'install/upgrade sur une VM.

## Notes

- Le port interne est choisi avec `ynh_port_available 3000` et reste privé ;
  seul nginx (80/443) est exposé.
- L'accès à `/dev/snd` (lecture bit-perfect sur le DAC) dépend du groupe
  `audio` de l'utilisateur système — assuré par `SupplementaryGroups=audio`.
- La musique se déclare comme source locale dans l'UI (ex. `/var/lib/auris`
  ou un dossier monté sous `/home/yunohost.multimedia`).
